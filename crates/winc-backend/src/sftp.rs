//! 标准 SFTP v3 会话：经系统 OpenSSH 的 `sftp` 子系统读写远端文件。
//!
//! 这里只做协议与进程，不碰界面。会话在调用线程上阻塞；上传/下载应按块推进并自行检查取消。
//! 请求编号从 1 递增；收到不认识的响应一律视为连接损坏，避免把错位的包当成功。

// 这里每个可能失败的公开方法都返回同一个 `SftpError`，错误分类已在类型上说明；
// 逐个重复 `# Errors` 段只会增加噪音。
#![allow(clippy::missing_errors_doc)]

use std::ffi::{OsStr, OsString};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// 一个 READ/WRITE 请求的载荷上限。OpenSSH 的 sftp-server 在 8.9 上单包最多 256 KiB；
/// 取 64 KiB 以控制在途内存，又不至于把吞吐压得太低。
pub const CHUNK: usize = 64 * 1024;

const INIT: u8 = 1;
const VERSION: u8 = 2;
const OPEN: u8 = 3;
const CLOSE: u8 = 4;
const READ: u8 = 5;
const WRITE: u8 = 6;
const FSTAT: u8 = 8;
const STAT: u8 = 17;
const OPENDIR: u8 = 11;
const READDIR: u8 = 12;
const REMOVE: u8 = 13;
const MKDIR: u8 = 14;
const RMDIR: u8 = 15;
const REALPATH: u8 = 16;
const RENAME: u8 = 18;
const STATUS: u8 = 101;
const HANDLE: u8 = 102;
const DATA: u8 = 103;
const NAME: u8 = 104;
const ATTRS: u8 = 105;

/// 打开标志：只读。
pub const P_READ: u32 = 0x1;
/// 打开标志：只写。
pub const P_WRITE: u32 = 0x2;
/// 打开标志：追加写。
pub const P_APPEND: u32 = 0x4;
/// 打开标志：不存在则创建。
pub const P_CREAT: u32 = 0x8;
/// 打开标志：存在则截断。
pub const P_TRUNC: u32 = 0x10;
/// 打开标志：必须不存在才创建。
pub const P_EXCL: u32 = 0x20;

const ATTR_SIZE: u32 = 0x1;
const ATTR_PERMISSIONS: u32 = 0x4;
const ATTR_ACMODTIME: u32 = 0x8;

/// SFTP 状态码。`Ok` 不是错误——请求成功时由调用方直接消费响应。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpError {
    /// 服务端以 STATUS 拒绝了请求。
    Status {
        /// 服务端状态码（1 EOF、2 不存在、3 权限不足、4 失败…）。
        code: u32,
        /// 服务端返回的说明文字。
        message: String,
    },
    /// 通道已结束（子进程退出、管道断开）。
    ConnectionLost(String),
    /// 响应不符合协议，已经无法继续信任这条会话。
    Protocol(String),
}

impl SftpError {
    /// 服务端状态码；连接或协议错误时没有状态码。
    pub fn code(&self) -> Option<u32> {
        match self {
            SftpError::Status { code, .. } => Some(*code),
            _ => None,
        }
    }
    /// 是否表示读到了文件或目录的末尾。
    pub fn is_eof(&self) -> bool {
        self.code() == Some(1)
    }
    /// 是否表示路径不存在。
    pub fn is_not_found(&self) -> bool {
        self.code() == Some(2)
    }
}

impl std::fmt::Display for SftpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SftpError::Status { code, message } => write!(f, "SFTP 请求失败（{code}）：{message}"),
            SftpError::ConnectionLost(text) => write!(f, "SFTP 连接已断开：{text}"),
            SftpError::Protocol(text) => write!(f, "SFTP 协议错误：{text}"),
        }
    }
}

impl std::error::Error for SftpError {}

impl From<io::Error> for SftpError {
    fn from(error: io::Error) -> Self {
        SftpError::ConnectionLost(error.to_string())
    }
}

/// 文件的属性子集：大小、权限与修改时间。文件类型从权限高位判断。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SftpAttrs {
    /// 文件大小（字节），服务端未给出时为空。
    pub size: Option<u64>,
    /// POSIX 权限位（含文件类型高位）。
    pub permissions: Option<u32>,
    /// 修改时间（Unix 秒）。
    pub mtime: Option<u32>,
}

impl SftpAttrs {
    /// 权限高位是否表明是目录。
    pub fn is_dir(&self) -> bool {
        self.permissions
            .is_some_and(|mode| mode & 0o170000 == 0o040000)
    }
    /// 权限高位是否表明是符号链接。
    pub fn is_symlink(&self) -> bool {
        self.permissions
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
    }
}

/// READDIR 返回的一项。`name` 可能是非 UTF-8 字节，调用方用 `lossy_name` 显示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    /// 原始文件名字节（可能不是 UTF-8）。
    pub name: Vec<u8>,
    /// `ls -l` 风格的长名，供显示辅助信息。
    pub long_name: Vec<u8>,
    /// 该目录项的属性。
    pub attrs: SftpAttrs,
}

impl DirEntry {
    /// 把文件名转成可显示的字符串（非法字节替换为 U+FFFD）。
    pub fn lossy_name(&self) -> String {
        String::from_utf8_lossy(&self.name).into_owned()
    }
    /// 该项是否是目录。
    pub fn is_dir(&self) -> bool {
        self.attrs.is_dir()
    }
}

/// 系统 OpenSSH 的 ssh 可执行文件。
///
/// Windows 上优先 `%SystemRoot%\System32\OpenSSH\ssh.exe`：PATH 里的 Git for Windows 的
/// `usr\bin\ssh.exe` 在非 msys 进程里会以 `couldn't create signal pipe` 失败。找不到时退回 PATH
/// 中的下一个候选（跳过 `Git\usr\bin`）；完全没有 ssh 才返回 `None`。
pub fn system_ssh() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("SystemRoot") {
            let own = PathBuf::from(&root)
                .join("System32")
                .join("OpenSSH")
                .join("ssh.exe");
            if own.is_file() {
                return Some(own);
            }
        }
        let path = std::env::var_os("PATH")?;
        let mut fallback = None;
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("ssh.exe");
            if !candidate.is_file() {
                continue;
            }
            let lower = candidate.to_string_lossy().to_ascii_lowercase();
            if lower.contains("\\git\\") && lower.contains("\\usr\\bin\\") {
                continue;
            }
            if lower.contains("system32") {
                return Some(candidate);
            }
            if fallback.is_none() {
                fallback = Some(candidate);
            }
        }
        fallback.or_else(|| Some(PathBuf::from("ssh")))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from("ssh"))
    }
}

/// 向 `ssh -T -s <dest> sftp` 子进程追加的环境变量。
pub type EnvPairs = Vec<(OsString, OsString)>;

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    push_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}

fn take_u32(buf: &[u8], at: &mut usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(*at..*at + 4)?.try_into().ok()?;
    *at += 4;
    Some(u32::from_be_bytes(bytes))
}

fn take_u64(buf: &[u8], at: &mut usize) -> Option<u64> {
    let bytes: [u8; 8] = buf.get(*at..*at + 8)?.try_into().ok()?;
    *at += 8;
    Some(u64::from_be_bytes(bytes))
}

fn take_bytes(buf: &[u8], at: &mut usize) -> Option<Vec<u8>> {
    let len = take_u32(buf, at)? as usize;
    let bytes = buf.get(*at..*at + len)?.to_vec();
    *at += len;
    Some(bytes)
}

fn parse_attrs(buf: &[u8], at: &mut usize) -> Option<SftpAttrs> {
    let flags = take_u32(buf, at)?;
    let mut attrs = SftpAttrs::default();
    if flags & ATTR_SIZE != 0 {
        attrs.size = Some(take_u64(buf, at)?);
    }
    if flags & 0x2 != 0 {
        take_u32(buf, at)?;
        take_u32(buf, at)?;
    }
    if flags & ATTR_PERMISSIONS != 0 {
        attrs.permissions = Some(take_u32(buf, at)?);
    }
    if flags & ATTR_ACMODTIME != 0 {
        let _atime = take_u32(buf, at)?;
        attrs.mtime = Some(take_u32(buf, at)?);
    }
    if flags & 0x8000_0000 != 0 {
        let count = take_u32(buf, at)?;
        for _ in 0..count {
            take_bytes(buf, at)?;
            take_bytes(buf, at)?;
        }
    }
    Some(attrs)
}

/// 一条 SFTP 会话。持有 ssh 子进程；`Drop` 会结束子进程。
pub struct SftpSession {
    child: Option<Child>,
    stdin: Option<BufWriter<ChildStdin>>,
    stdout: BufReader<ChildStdout>,
    stderr: Arc<Mutex<Vec<u8>>>,
    drain: Option<JoinHandle<()>>,
    next_id: u32,
    version: u32,
}

/// 服务端响应包大小的上限，防止损坏的长度前缀把内存吃光。
const MAX_PACKET: usize = 8 * 1024 * 1024;

impl SftpSession {
    /// 启动 `program`（通常是系统 ssh）并用给定的参数与环境变量建立会话。
    ///
    /// `args` 结尾应为目标的 `sftp` 子系统命令，例如 `["-T", "-s", "user@host", "sftp"]`。
    /// 标准输入/输出被协议占用，因此密码只能经 askpass（环境变量）提供。
    pub fn connect(program: &OsStr, args: &[OsString], env: &EnvPairs) -> Result<Self, SftpError> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in env {
            command.env(key, value);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("ssh 没有标准输入"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("ssh 没有标准输出"))?;
        let mut stderr = child
            .stderr
            .take()
            .ok_or_else(|| io::Error::other("ssh 没有标准错误"))?;
        let shared = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&shared);
        let drain = std::thread::Builder::new()
            .name("winc-sftp-stderr".into())
            .spawn(move || {
                let mut chunk = [0u8; 4096];
                while let Ok(read) = stderr.read(&mut chunk) {
                    if read == 0 {
                        break;
                    }
                    if let Ok(mut text) = sink.lock() {
                        let start = text.len().saturating_sub(2048);
                        text.extend_from_slice(&chunk[..read]);
                        if text.len() > 8192 {
                            text.drain(..start + read);
                        }
                    }
                }
            })
            .ok();
        let mut session = SftpSession {
            child: Some(child),
            stdin: Some(BufWriter::new(stdin)),
            stdout: BufReader::new(stdout),
            stderr: shared,
            drain,
            next_id: 1,
            version: 0,
        };
        session.handshake()?;
        Ok(session)
    }

    /// 握手后服务端给出的 SFTP 版本（本模块只接受 3）。
    pub fn version(&self) -> u32 {
        self.version
    }

    /// ssh 子进程的进程号。
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    /// 子进程 stderr 的尾部（最多保留约 8 KiB），用于断连时给出原因。
    pub fn stderr_text(&self) -> String {
        self.stderr
            .lock()
            .map(|text| String::from_utf8_lossy(&text).trim().to_string())
            .unwrap_or_default()
    }

    fn handshake(&mut self) -> Result<(), SftpError> {
        let mut payload = Vec::with_capacity(5);
        payload.push(INIT);
        push_u32(&mut payload, 3);
        self.send_packet(&payload)?;
        let packet = self.read_packet()?;
        let mut at = 0;
        let Some(&VERSION) = packet.first() else {
            return Err(SftpError::Protocol("握手响应不是 VERSION".into()));
        };
        at += 1;
        self.version = take_u32(&packet, &mut at)
            .ok_or_else(|| SftpError::Protocol("VERSION 包缺少版本号".into()))?;
        if self.version != 3 {
            return Err(SftpError::Protocol(format!(
                "只支持 SFTP v3，服务端为 v{}",
                self.version
            )));
        }
        Ok(())
    }

    fn send_packet(&mut self, payload: &[u8]) -> Result<(), SftpError> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(SftpError::ConnectionLost("标准输入已关闭".into()));
        };
        stdin.write_all(&(payload.len() as u32).to_be_bytes())?;
        stdin.write_all(payload)?;
        stdin.flush()?;
        Ok(())
    }

    fn read_packet(&mut self) -> Result<Vec<u8>, SftpError> {
        let mut header = [0u8; 4];
        if let Err(error) = self.stdout.read_exact(&mut header) {
            let reason = self.stderr_text();
            let text = if reason.is_empty() {
                error.to_string()
            } else {
                reason
            };
            return Err(SftpError::ConnectionLost(text));
        }
        let size = u32::from_be_bytes(header) as usize;
        if size == 0 || size > MAX_PACKET {
            return Err(SftpError::Protocol(format!("包大小异常：{size}")));
        }
        let mut packet = vec![0u8; size];
        self.stdout
            .read_exact(&mut packet)
            .map_err(|error| SftpError::ConnectionLost(error.to_string()))?;
        Ok(packet)
    }

    fn request(&mut self, kind: u8, body: &[u8]) -> Result<(u8, Vec<u8>), SftpError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let mut payload = Vec::with_capacity(body.len() + 5);
        payload.push(kind);
        push_u32(&mut payload, id);
        payload.extend_from_slice(body);
        self.send_packet(&payload)?;
        let packet = self.read_packet()?;
        let Some((&answer, rest)) = packet.split_first() else {
            return Err(SftpError::Protocol("收到空包".into()));
        };
        let mut at = 0;
        let got =
            take_u32(rest, &mut at).ok_or_else(|| SftpError::Protocol("响应缺少编号".into()))?;
        if got != id || answer == VERSION {
            return Err(SftpError::Protocol(format!(
                "响应编号错位：期望 {id}，收到 {got}"
            )));
        }
        Ok((answer, rest[at..].to_vec()))
    }

    /// 以 `pflags` 打开远端文件，返回句柄字节。创建新文件时写入 0o644 权限。
    pub fn open(&mut self, path: &[u8], pflags: u32) -> Result<Vec<u8>, SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, path);
        push_u32(&mut body, pflags);
        if pflags & P_CREAT != 0 {
            push_u32(&mut body, ATTR_PERMISSIONS);
            push_u32(&mut body, 0o644);
        } else {
            push_u32(&mut body, 0);
        }
        let (kind, rest) = self.request(OPEN, &body)?;
        match kind {
            HANDLE => {
                let mut at = 0;
                take_bytes(&rest, &mut at)
                    .ok_or_else(|| SftpError::Protocol("HANDLE 包过短".into()))
            }
            STATUS => Err(status_error(&rest)),
            other => Err(SftpError::Protocol(format!("OPEN 的响应类型异常：{other}"))),
        }
    }

    /// 关闭远端句柄。服务端返回非 0 状态时是错误，不能当成功。
    pub fn close(&mut self, handle: &[u8]) -> Result<(), SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, handle);
        let (kind, rest) = self.request(CLOSE, &body)?;
        ensure_ok(kind, &rest)
    }

    /// 从 `offset` 读至多 `len` 字节；到文件末尾（EOF）时返回 `Ok(None)`。
    pub fn read(
        &mut self,
        handle: &[u8],
        offset: u64,
        len: u32,
    ) -> Result<Option<Vec<u8>>, SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, handle);
        push_u64(&mut body, offset);
        push_u32(&mut body, len);
        let (kind, rest) = self.request(READ, &body)?;
        match kind {
            DATA => {
                let mut at = 0;
                take_bytes(&rest, &mut at)
                    .map(Some)
                    .ok_or_else(|| SftpError::Protocol("DATA 包过短".into()))
            }
            STATUS => {
                let error = status_error(&rest);
                if error.is_eof() { Ok(None) } else { Err(error) }
            }
            other => Err(SftpError::Protocol(format!("READ 的响应类型异常：{other}"))),
        }
    }

    /// 从 `offset` 写入 `data`。
    pub fn write(&mut self, handle: &[u8], offset: u64, data: &[u8]) -> Result<(), SftpError> {
        let mut body = Vec::with_capacity(data.len() + 16);
        push_bytes(&mut body, handle);
        push_u64(&mut body, offset);
        push_bytes(&mut body, data);
        let (kind, rest) = self.request(WRITE, &body)?;
        ensure_ok(kind, &rest)
    }

    /// 已打开句柄的属性（大小等）。
    pub fn fstat(&mut self, handle: &[u8]) -> Result<SftpAttrs, SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, handle);
        let (kind, rest) = self.request(FSTAT, &body)?;
        parse_attrs_response(kind, &rest)
    }

    /// 路径的属性（跟随符号链接）。
    pub fn stat(&mut self, path: &[u8]) -> Result<SftpAttrs, SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, path);
        let (kind, rest) = self.request(STAT, &body)?;
        parse_attrs_response(kind, &rest)
    }

    /// 打开目录句柄。
    pub fn opendir(&mut self, path: &[u8]) -> Result<Vec<u8>, SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, path);
        let (kind, rest) = self.request(OPENDIR, &body)?;
        match kind {
            HANDLE => {
                let mut at = 0;
                take_bytes(&rest, &mut at)
                    .ok_or_else(|| SftpError::Protocol("HANDLE 包过短".into()))
            }
            STATUS => Err(status_error(&rest)),
            other => Err(SftpError::Protocol(format!(
                "OPENDIR 的响应类型异常：{other}"
            ))),
        }
    }

    /// 读一批目录项；目录已读完（EOF）时返回 `Ok(None)`。
    pub fn readdir(&mut self, handle: &[u8]) -> Result<Option<Vec<DirEntry>>, SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, handle);
        let (kind, rest) = self.request(READDIR, &body)?;
        match kind {
            NAME => parse_names(&rest).map(Some),
            STATUS => {
                let error = status_error(&rest);
                if error.is_eof() { Ok(None) } else { Err(error) }
            }
            other => Err(SftpError::Protocol(format!(
                "READDIR 的响应类型异常：{other}"
            ))),
        }
    }

    /// 列目录（自动打开、读尽、关闭），不包含 `.` 与 `..`。
    pub fn list_dir(&mut self, path: &[u8]) -> Result<Vec<DirEntry>, SftpError> {
        let handle = self.opendir(path)?;
        let mut entries = Vec::new();
        loop {
            match self.readdir(&handle) {
                Ok(Some(mut batch)) => {
                    entries.extend(
                        batch
                            .drain(..)
                            .filter(|e| e.name != b"." && e.name != b".."),
                    );
                }
                Ok(None) => break,
                Err(error) => {
                    let _ = self.close(&handle);
                    return Err(error);
                }
            }
        }
        self.close(&handle)?;
        Ok(entries)
    }

    /// 创建目录（权限 0o755）。
    pub fn mkdir(&mut self, path: &[u8]) -> Result<(), SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, path);
        push_u32(&mut body, ATTR_PERMISSIONS);
        push_u32(&mut body, 0o755);
        let (kind, rest) = self.request(MKDIR, &body)?;
        ensure_ok(kind, &rest)
    }

    /// 删除空目录。
    pub fn rmdir(&mut self, path: &[u8]) -> Result<(), SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, path);
        let (kind, rest) = self.request(RMDIR, &body)?;
        ensure_ok(kind, &rest)
    }

    /// 删除文件。
    pub fn remove(&mut self, path: &[u8]) -> Result<(), SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, path);
        let (kind, rest) = self.request(REMOVE, &body)?;
        ensure_ok(kind, &rest)
    }

    /// SFTP v3 的 RENAME：服务端目标存在时会失败（不覆盖）。
    pub fn rename(&mut self, old: &[u8], new: &[u8]) -> Result<(), SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, old);
        push_bytes(&mut body, new);
        let (kind, rest) = self.request(RENAME, &body)?;
        ensure_ok(kind, &rest)
    }

    /// 规范化远端路径（服务端解析 `~`、相对路径与符号链接）。
    pub fn realpath(&mut self, path: &[u8]) -> Result<String, SftpError> {
        let mut body = Vec::new();
        push_bytes(&mut body, path);
        let (kind, rest) = self.request(REALPATH, &body)?;
        match kind {
            NAME => {
                let entries = parse_names(&rest)?;
                let first = entries
                    .into_iter()
                    .next()
                    .ok_or_else(|| SftpError::Protocol("REALPATH 没有返回路径".into()))?;
                Ok(first.lossy_name())
            }
            STATUS => Err(status_error(&rest)),
            other => Err(SftpError::Protocol(format!(
                "REALPATH 的响应类型异常：{other}"
            ))),
        }
    }
}

fn status_error(rest: &[u8]) -> SftpError {
    let mut at = 0;
    let Some(code) = take_u32(rest, &mut at) else {
        return SftpError::Protocol("STATUS 包过短".into());
    };
    let message = take_bytes(rest, &mut at)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    SftpError::Status { code, message }
}

fn ensure_ok(kind: u8, rest: &[u8]) -> Result<(), SftpError> {
    if kind == STATUS {
        let error = status_error(rest);
        if error.code() == Some(0) {
            Ok(())
        } else {
            Err(error)
        }
    } else {
        Err(SftpError::Protocol(format!("期望 STATUS，收到类型 {kind}")))
    }
}

fn parse_attrs_response(kind: u8, rest: &[u8]) -> Result<SftpAttrs, SftpError> {
    match kind {
        ATTRS => {
            let mut at = 0;
            parse_attrs(rest, &mut at).ok_or_else(|| SftpError::Protocol("ATTRS 包格式错误".into()))
        }
        STATUS => Err(status_error(rest)),
        other => Err(SftpError::Protocol(format!("期望 ATTRS，收到类型 {other}"))),
    }
}

fn parse_names(rest: &[u8]) -> Result<Vec<DirEntry>, SftpError> {
    let mut at = 0;
    let count =
        take_u32(rest, &mut at).ok_or_else(|| SftpError::Protocol("NAME 包缺少计数".into()))?;
    let mut entries = Vec::new();
    for _ in 0..count.min(1_000_000) {
        let name = take_bytes(rest, &mut at)
            .ok_or_else(|| SftpError::Protocol("NAME 包缺少文件名".into()))?;
        let long_name = take_bytes(rest, &mut at)
            .ok_or_else(|| SftpError::Protocol("NAME 包缺少长名".into()))?;
        let attrs = parse_attrs(rest, &mut at)
            .ok_or_else(|| SftpError::Protocol("NAME 包缺少属性".into()))?;
        entries.push(DirEntry {
            name,
            long_name,
            attrs,
        });
    }
    Ok(entries)
}

impl Drop for SftpSession {
    fn drop(&mut self) {
        self.stdin.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(drain) = self.drain.take() {
            let _ = drain.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(text: &str) -> OsString {
        OsString::from(text)
    }

    fn str_bytes(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        push_bytes(&mut out, text.as_bytes());
        out
    }

    #[test]
    fn attrs_parse_size_permissions_and_time() {
        let mut buf = Vec::new();
        push_u32(&mut buf, ATTR_SIZE | ATTR_PERMISSIONS | ATTR_ACMODTIME);
        push_u64(&mut buf, 1234);
        push_u32(&mut buf, 0o100644);
        push_u32(&mut buf, 111);
        push_u32(&mut buf, 222);
        let mut at = 0;
        let attrs = parse_attrs(&buf, &mut at).unwrap();
        assert_eq!(attrs.size, Some(1234));
        assert_eq!(attrs.permissions, Some(0o100644));
        assert_eq!(attrs.mtime, Some(222));
        assert!(!attrs.is_dir());
        assert_eq!(at, buf.len());
    }

    #[test]
    fn attrs_parse_only_the_flags_present() {
        let mut buf = Vec::new();
        push_u32(&mut buf, ATTR_PERMISSIONS);
        push_u32(&mut buf, 0o040755);
        let mut at = 0;
        let attrs = parse_attrs(&buf, &mut at).unwrap();
        assert_eq!(attrs.size, None);
        assert!(attrs.is_dir());
        assert_eq!(at, buf.len());
    }

    #[test]
    fn names_parse_entries_with_attrs() {
        let mut buf = Vec::new();
        push_u32(&mut buf, 2);
        buf.extend(str_bytes("a.txt"));
        buf.extend(str_bytes("-rw-r--r-- 1 u g 5 Jan 1 00:00 a.txt"));
        push_u32(&mut buf, ATTR_SIZE | ATTR_PERMISSIONS);
        push_u64(&mut buf, 5);
        push_u32(&mut buf, 0o100644);
        buf.extend(str_bytes("dir"));
        buf.extend(str_bytes("drwxr-xr-x 1 u g 0 Jan 1 00:00 dir"));
        push_u32(&mut buf, ATTR_PERMISSIONS);
        push_u32(&mut buf, 0o040755);
        let entries = parse_names(&buf).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].lossy_name(), "a.txt");
        assert_eq!(entries[0].attrs.size, Some(5));
        assert!(entries[1].is_dir());
        assert!(parse_names(&[0, 0, 0, 1]).is_err());
    }

    #[test]
    fn status_keeps_code_and_message() {
        let mut buf = Vec::new();
        push_u32(&mut buf, 2);
        push_bytes(&mut buf, b"No such file");
        push_bytes(&mut buf, b"en");
        let error = status_error(&buf);
        assert_eq!(error.code(), Some(2));
        assert!(error.is_not_found());
        assert!(error.to_string().contains("No such file"));
        assert!(ensure_ok(STATUS, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_ok());
        assert!(ensure_ok(STATUS, &[0, 0, 0, 4]).is_err());
        assert!(ensure_ok(HANDLE, &[]).is_err());
    }

    #[test]
    fn ssh_program_is_absolute_on_windows() {
        let Some(program) = system_ssh() else {
            return;
        };
        #[cfg(windows)]
        assert!(program.is_absolute(), "{}", program.display());
        #[cfg(not(windows))]
        assert_eq!(program, PathBuf::from("ssh"));
    }

    #[test]
    #[ignore = "需要实机 SFTP：设置 WINC_SFTP_TEST_PROGRAM/ARGS/ENV 后 --ignored 运行"]
    fn real_server_smoke() {
        let Ok(program) = std::env::var("WINC_SFTP_TEST_PROGRAM") else {
            return;
        };
        let args: Vec<OsString> = std::env::var("WINC_SFTP_TEST_ARGS")
            .unwrap_or_default()
            .split('\t')
            .filter(|part| !part.is_empty())
            .map(OsString::from)
            .collect();
        let env: EnvPairs = std::env::var("WINC_SFTP_TEST_ENV")
            .unwrap_or_default()
            .split('\n')
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (os(key), os(value)))
            .collect();
        let mut session = SftpSession::connect(OsStr::new(&program), &args, &env).expect("连接");
        assert_eq!(session.version(), 3);
        let home = session.realpath(b".").expect("realpath");
        assert!(home.starts_with('/'), "home={home}");
        let dir = format!("{home}/.winc_sftp_smoke_{}", std::process::id());
        session.mkdir(dir.as_bytes()).expect("mkdir");
        let file = format!("{dir}/hello.txt");
        let handle = session
            .open(file.as_bytes(), P_WRITE | P_CREAT | P_TRUNC)
            .expect("open write");
        session.write(&handle, 0, b"hello world").expect("write");
        session.close(&handle).expect("close write");
        let attrs = session.stat(file.as_bytes()).expect("stat");
        assert_eq!(attrs.size, Some(11));
        let handle = session.open(file.as_bytes(), P_READ).expect("open read");
        let first = session.read(&handle, 0, 5).expect("read").expect("data");
        assert_eq!(first, b"hello");
        let rest = session
            .read(&handle, 5, CHUNK as u32)
            .expect("read")
            .expect("data");
        assert_eq!(rest, b" world");
        assert!(session.read(&handle, 11, 16).expect("read eof").is_none());
        session.close(&handle).expect("close read");
        let renamed = format!("{dir}/hello2.txt");
        session
            .rename(file.as_bytes(), renamed.as_bytes())
            .expect("rename");
        let entries = session.list_dir(dir.as_bytes()).expect("list");
        let names: Vec<String> = entries.iter().map(DirEntry::lossy_name).collect();
        assert_eq!(names, vec!["hello2.txt".to_string()]);
        assert_eq!(entries[0].attrs.size, Some(11));
        session.remove(renamed.as_bytes()).expect("remove");
        session.rmdir(dir.as_bytes()).expect("rmdir");
        let stderr = session.stderr_text();
        assert!(
            !stderr.contains("hello world"),
            "stderr 不应含文件内容：{stderr}"
        );
    }
}

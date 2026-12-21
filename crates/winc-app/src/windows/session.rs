//! 查询当前 Windows 会话是否已锁定。

use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSSessionInfoEx,
};

/// 当前会话是否处于锁屏状态；查询失败时返回 `false`，避免误锁。
///
/// `WTSSessionInfoEx` 的 `SessionFlags` 只有在 Level 为 1 时有效：0 表示锁定，1 表示解锁。
#[allow(unsafe_code)] // WTSQuerySessionInformationW、WTSFreeMemory
pub(crate) fn session_locked() -> bool {
    let mut buffer = std::ptr::null_mut();
    let mut bytes = 0u32;
    // SAFETY: 传入当前会话，缓冲区由系统分配并在读取后释放。
    let ok = unsafe {
        WTSQuerySessionInformationW(
            std::ptr::null_mut(),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        )
    };
    if ok == 0 || buffer.is_null() || (bytes as usize) < std::mem::size_of::<WTSINFOEXW>() {
        return false;
    }
    // SAFETY: 上面已校验缓冲区大小；`read_unaligned` 不要求指针对齐。
    let info = unsafe { std::ptr::read_unaligned(buffer.cast::<WTSINFOEXW>()) };
    // SAFETY: 缓冲区由 WTS 分配，必须用 WTSFreeMemory 释放。
    unsafe { WTSFreeMemory(buffer.cast()) };
    // SAFETY: Level 为 1 时联合的 `WTSInfoExLevel1` 分支有效。
    info.Level == 1
        && unsafe { info.Data.WTSInfoExLevel1.SessionFlags } == WTS_SESSIONSTATE_LOCK as i32
}

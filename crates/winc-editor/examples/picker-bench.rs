//! 转到文件的性能测量程序，供 `cargo xtask bench` 调用。
//!
//! 在 release 构建下测量三项指标：本仓库的文件表建表耗时、附加目录增量更新耗时、按前缀键入
//! 查询的耗时。输出 `WINC key=value` 形式的行，由 xtask 解析并对照预算。

#![allow(
    clippy::disallowed_methods,
    reason = "基准程序只访问本机的临时目录与仓库目录"
)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use winc_editor::{Changes, FileIndex};

/// 附加目录中的样本文件数（个）。建表时一并收录，增量更新只应探查发生变化的那一条路径。
const EXTRA_FILES: usize = 1000;
/// 等待后台文件表的轮询间隔。
const WAIT_STEP: Duration = Duration::from_millis(5);
/// 等待后台文件表的超时时间。
const WAIT_LIMIT: Duration = Duration::from_secs(120);

fn main() {
    let mut args = std::env::args().skip(1);
    let repo = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let scratch = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("winc-picker-bench"));
    if let Err(error) = run(&repo, &scratch) {
        eprintln!("picker-bench: {error}");
        std::process::exit(1);
    }
}

fn run(repo: &Path, scratch: &Path) -> Result<(), String> {
    let extra = scratch.join("extra");
    prepare_extra(&extra).map_err(|error| format!("准备附加目录样本失败：{error}"))?;
    let new_file = extra.join("bench-new.rs");
    let _ = fs::remove_file(&new_file);

    let (tx, rx) = mpsc::channel();
    let started = Instant::now();
    let mut index = FileIndex::spawn_with(repo, std::slice::from_ref(&extra), move || {
        let _ = tx.send(());
    });
    settle(&mut index, &rx)?;
    let build_ms = started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "WINC picker_build_ms={build_ms:.3} picker_files={}",
        index.len()
    );

    let queries = [
        "winc-app/src/app/workspace/picker.rs",
        "Cargo.toml",
        "workspace/picker",
        "winc-vault",
    ];
    let mut query_times = Vec::new();
    for query in queries {
        index.forget_query();
        for end in 1..=query.len() {
            let prefix = &query[..end];
            let started = Instant::now();
            let hits = index.search(prefix);
            std::hint::black_box(hits.len());
            query_times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
    }
    println!(
        "WINC picker_query_p50_ms={:.3} picker_query_p95_ms={:.3}",
        percentile(&query_times, 0.5),
        percentile(&query_times, 0.95)
    );

    // 文件系统里的新文件已经写好，这里只测从收到变化通知到文件表更新完成的时间。
    fs::write(&new_file, "// bench\n").map_err(|error| format!("写入附加目录样本失败：{error}"))?;
    let started = Instant::now();
    index.apply(
        Changes {
            paths: vec![new_file.clone()],
            ..Default::default()
        },
        std::slice::from_ref(&extra),
    );
    let changed = settle(&mut index, &rx)?;
    let patch_ms = started.elapsed().as_secs_f64() * 1000.0;
    let _ = fs::remove_file(&new_file);
    if !changed {
        return Err("附加目录的增量更新没有返回新的文件表".to_owned());
    }
    println!("WINC picker_patch_ms={patch_ms:.3}");
    Ok(())
}

/// 等待后台文件表就绪，返回这次 `poll` 是否换用了新表。
fn settle(index: &mut FileIndex, rx: &mpsc::Receiver<()>) -> Result<bool, String> {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let changed = index.poll();
        if index.is_ready() {
            return Ok(changed);
        }
        if Instant::now() >= deadline {
            return Err("等待后台文件表超时".to_owned());
        }
        match rx.recv_timeout(WAIT_STEP) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err("后台文件表线程已退出".to_owned());
            }
        }
    }
}

/// 准备附加目录样本；已经准备好时直接复用。
fn prepare_extra(extra: &Path) -> io::Result<()> {
    let marker = extra.join(".ready");
    if marker.is_file() {
        return Ok(());
    }
    fs::create_dir_all(extra)?;
    for i in 0..EXTRA_FILES {
        let dir = extra.join(format!("dir{}", i / 20));
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(format!("file{i}.rs")), "fn bench() {}\n")?;
    }
    fs::write(marker, "ok")?;
    Ok(())
}

fn percentile(values: &[f64], q: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = ((sorted.len().saturating_sub(1)) as f64 * q) as usize;
    sorted.get(at).copied().unwrap_or(f64::NAN)
}

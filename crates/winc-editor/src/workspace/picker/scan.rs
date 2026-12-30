//! 收集工作区的文件：整体遍历，以及按目录中的变化增量更新。

use winc_search::MATCHER_DIRS;

use super::*;

/// 遍历 `root` 和各个附加的目录 `extra`（路径前缀、目录），合成一张文件表。
///
/// 附加的目录中的路径以前缀加 `/` 开头；总数超过 `limit` 时先收根目录的。
pub(super) fn collect_all(
    root: &Path,
    extra: &[(String, PathBuf)],
    limit: usize,
    cancel: &AtomicBool,
) -> Files {
    with_parts(collect(root, limit, cancel), extra, limit, cancel)
}

/// 把各部分 `parts`（路径前缀、目录）各自遍历后并入 `main`：部分中的路径以前缀加 `/` 开头；
/// 总数超过 `limit` 时先收 `main` 的，再按顺序收各部分的。
fn with_parts(
    main: Files,
    parts: &[(String, PathBuf)],
    limit: usize,
    cancel: &AtomicBool,
) -> Files {
    if parts.is_empty() {
        return main;
    }
    let mut paths: Packed = main.paths.iter().collect();
    let mut dirs: Vec<String> = main.dirs.iter().map(str::to_owned).collect();
    let mut scratch = String::new();
    let mut failed = main.failed;
    for (label, folder) in parts {
        let part = collect(folder, limit.saturating_sub(paths.len()), cancel);
        failed |= part.failed;
        dirs.push(label.clone());
        dirs.extend(part.dirs.iter().map(|dir| format!("{label}/{dir}")));
        for path in part.paths.iter() {
            scratch.clear();
            scratch.push_str(label);
            scratch.push('/');
            scratch.push_str(path);
            paths.push(&scratch);
        }
    }
    let mut table = Files::sorted(&paths, limit);
    table.layers = main.layers;
    table.failed = failed;
    table.dirs = DirSet::new(dirs.iter().map(String::as_str));
    table
}

/// 遍历 `root`，收齐文件，排序后放进文件表。
///
/// 被忽略、自身又是版本库根目录的目录（嵌套的版本库，见 [`winc_search::nested_repositories`]）
/// 不归 `root` 的规则管：在收录的各层中遇到时，按自身的规则遍历后并入，路径前缀是该目录的相对路径。
///
/// 按层（广度优先）遍历：文件超过 `limit` 个时只收录浅层，整层整层地收，收录结果只取决于目录
/// 内容。不用深度优先：它要先走完一棵很深的子树，才知道浅层放不放得下。忽略规则与全局搜索相同
/// （[`ignore::IncrementalIgnore`]），每列出 [`MATCHER_DIRS`] 个目录换一个匹配器以限制规则缓存
/// （家目录能占一百多 MB）；只用一个线程，因为 macOS 的分配器不回收短命线程用过的内存。
pub(super) fn collect(root: &Path, limit: usize, cancel: &AtomicBool) -> Files {
    if winc_backend::is_remote(root) {
        return collect_remote(root, limit, cancel);
    }
    let fresh = || walker(root).build_matchers().into_iter().next();
    let mut matcher = fresh();
    let mut listed = 0;
    let mut frontier: Packed = [""].into_iter().collect();
    // 路径都放进 `Packed`，拼路径用同一个 `scratch`，遍历中不为每个文件和目录单独分配内存。
    let (mut files, mut dirs, mut scratch) = (Packed::default(), Packed::default(), String::new());
    let mut layers = None;
    let mut nested: Vec<String> = Vec::new();

    for depth in 1.. {
        if frontier.is_empty() {
            break;
        }
        // 这一层的文件直接加进 `files`；加进去会超过 `limit` 时，退回到这一层之前。
        let (before, nested_before) = (files.len(), nested.len());
        let mut next = Packed::default();
        let mut full = false;
        for dir in frontier.iter() {
            if cancel.load(Ordering::Relaxed) {
                return Files::default();
            }
            listed += 1;
            if listed % MATCHER_DIRS == 0 {
                matcher = fresh();
            }
            list(
                root,
                dir,
                matcher.as_mut(),
                &mut scratch,
                (&mut files, &mut next, &mut nested),
            );
            // 第 1 层自己就超过 `limit` 时也要列完，排序后收录前 `limit` 个。
            if depth > 1 && files.len() > limit {
                full = true;
                break;
            }
        }
        if full {
            files.truncate(before);
            nested.truncate(nested_before);
            layers = Some(depth - 1);
            break;
        }
        for dir in frontier.iter().filter(|dir| !dir.is_empty()) {
            dirs.push(dir);
        }
        frontier = next;
    }

    let mut table = Files::sorted(&files, limit);
    table.layers = layers;
    table.dirs = DirSet::new(dirs.iter());
    let parts: Vec<(String, PathBuf)> = (nested.into_iter())
        .map(|rel| {
            let path = root.join(&rel);
            (rel, path)
        })
        .collect();
    with_parts(table, &parts, limit, cancel)
}

/// 列出 `dir`（相对路径）中不被忽略的文件和目录，相对路径分别放进 `files`、`dirs`；
/// 被忽略的嵌套版本库放进 `nested`。
///
/// 不跟随符号链接，与 `ignore` 的遍历相同。`scratch` 是拼路径用的缓冲，内容不保留。
fn list(
    root: &Path,
    dir: &str,
    matcher: Option<&mut ignore::IncrementalIgnore>,
    scratch: &mut String,
    (files, dirs, nested): (&mut Packed, &mut Packed, &mut Vec<String>),
) {
    let Ok(entries) = winc_backend::fs::read_dir(root.join(dir)) else {
        return;
    };
    let mut matcher = matcher;
    let parent = root.join(dir);
    let (_, rules) = winc_search::rules_for(&parent);
    for entry in entries.flatten() {
        let Some(name) = entry.name.to_str() else {
            continue;
        };
        let kind = entry.kind;
        if rules.excludes_child(&parent, name, kind.is_dir()) {
            continue;
        }
        // `entry.path()` 需要分配，只为符号链接计算。
        let file = kind.is_file() || kind.is_symlink() && is_listed_file(kind, &entry.path());
        if !file && !kind.is_dir() {
            continue;
        }
        scratch.clear();
        if !dir.is_empty() {
            scratch.push_str(dir);
            scratch.push('/');
        }
        scratch.push_str(name);
        if let Some(matcher) = matcher.as_deref_mut()
            && matcher.matched(scratch.as_str(), kind.is_dir()).is_ignore()
        {
            if kind.is_dir() && winc_search::is_repository(&root.join(scratch.as_str())) {
                nested.push(scratch.clone());
            }
            continue;
        }
        if file {
            files.push(scratch);
        } else {
            dirs.push(scratch);
        }
    }
}

/// 一次后台更新的结果：新的文件表（不需要变化时为 `None`），以及确认已不存在的路径（相对路径，
/// 以 `/` 分隔），调用方据此清理别处记着的这些文件。
pub(super) struct Patched {
    pub(super) files: Option<Files>,
    pub(super) missing: Vec<String>,
    /// 本次更新是否退化成整表重新遍历；测试据此断言附加目录的增量更新不触发整表重扫。
    #[allow(dead_code, reason = "只在测试里读取，用来断言增量更新没有整表重新遍历")]
    pub(super) rewalked: bool,
    /// 本次查看的变化路径条目数；测试据此断言只探查发生变化的路径。
    #[allow(dead_code, reason = "只在测试里读取，用来断言只探查发生变化的路径")]
    pub(super) probes: usize,
}

/// 按变化的路径更新文件表；任务被取消，或远端的目录没能查看时返回 `None`，文件表保持原样。
///
/// 变化的路径可以属于根目录或附加的目录 `extra`（表内路径以前缀加 `/` 开头）。只看已遍历过
/// 的目录里的变化：被忽略或因太深而未收录的目录与文件表无关。表里已有就不动，没有就加上
/// （目录则收录它下面的内容）；不存在或被忽略就从表里去掉。变化的路径各自的样子按与遍历相同的
/// 规则查看（[`winc_search::probe`]）；远端的目录由远端的服务进程一次查看完。
///
/// `.gitignore`、`.ignore` 变化时重新收录它所在的目录（根目录时整个重新遍历）；附加目录的前缀
/// 与 `extra` 记录的不同（根目录下出现了同名的项等）时整个重新遍历；更新后的文件数超过
/// [`MAX_FILES`] 时也整个重新遍历。
pub(super) fn patch(
    root: &Path,
    base: &Files,
    paths: &[PathBuf],
    extra: &[(String, PathBuf)],
    cancel: &AtomicBool,
) -> Option<Patched> {
    // 附加目录的前缀取决于根目录下有没有同名的项；前缀可能变了时整表重新遍历，由新一轮遍历
    // 重新确定前缀。
    let folders: Vec<PathBuf> = extra.iter().map(|(_, folder)| folder.clone()).collect();
    let labels: Vec<String> = extra.iter().map(|(label, _)| label.clone()).collect();
    let fresh: Vec<(String, PathBuf)> = folder_prefixes(root, &folders)
        .into_iter()
        .zip(folders.iter().cloned())
        .collect();
    let whole = |cancel| {
        Some(Patched {
            files: Some(collect_all(root, &fresh, MAX_FILES, cancel)),
            missing: Vec::new(),
            rewalked: true,
            probes: 0,
        })
    };
    if fresh.iter().map(|(label, _)| label).ne(labels.iter()) {
        return whole(cancel);
    }
    // 每个工作区目录一组：下标 0 是根目录，其后是 `extra`；组内是相对于该目录的变化路径。
    let mut wanted: Vec<Vec<String>> = vec![Vec::new(); extra.len() + 1];
    for path in paths {
        let Some((group, rel)) = locate(root, extra, path) else {
            continue;
        };
        let (parent, name) = rel.rsplit_once('/').unwrap_or(("", rel.as_str()));
        let walked = match group {
            0 => base.walked(parent),
            group => base.walked(&labelled(&extra[group - 1].0, parent)),
        };
        if !walked {
            continue;
        }
        if name == ".gitignore" || name == ".ignore" {
            if parent.is_empty() {
                // 根目录的规则影响整张表；附加目录的规则只影响它自己那一部分。
                if group == 0 {
                    return whole(cancel);
                }
                wanted[group].push(String::new());
                continue;
            }
            wanted[group].push(parent.to_owned());
        } else {
            wanted[group].push(rel);
        }
    }
    // 按路径的层级排序：目录之下的路径紧随其后，重新收录过的目录下的变化不必再看。
    for list in &mut wanted {
        list.sort_by(|a, b| Path::new(a).cmp(Path::new(b)));
        list.dedup();
    }
    if wanted.iter().all(Vec::is_empty) {
        return Some(Patched {
            files: None,
            missing: Vec::new(),
            rewalked: false,
            probes: 0,
        });
    }

    let mut removed: HashSet<String> = HashSet::new();
    let (mut added, mut dirs, mut missing) = (Vec::new(), Vec::new(), Vec::new());
    let mut probes_run = 0usize;
    for (group, rels) in wanted.iter().enumerate() {
        if rels.is_empty() {
            continue;
        }
        probes_run += rels.len();
        let (label, folder) = match group {
            0 => ("", root),
            group => (extra[group - 1].0.as_str(), extra[group - 1].1.as_path()),
        };
        let probes = match winc_backend::is_remote(folder) {
            true => probe_remote(folder, rels, base.layers, cancel)?,
            false => winc_search::probe(folder, rels, base.layers, cancel),
        };
        if cancel.load(Ordering::Relaxed) || probes.len() != rels.len() {
            return None;
        }
        for (rel, probe) in rels.iter().zip(probes) {
            let full = labelled(label, rel);
            let was_file = base.position(&full).is_some();
            let was_dir = base.dirs.contains(full.as_str());
            match probe {
                Probe::File if was_file && !was_dir => {}
                Probe::File => {
                    if was_dir {
                        removed.insert(full.clone());
                    }
                    added.push(full);
                }
                // 目录可能被整个换掉（删除后把另一个目录改名移入），此时只有这一条通知，里面的
                // 文件没有各自的通知，因此与磁盘对照；没有变化时不更新文件表。
                Probe::Dir {
                    mut files,
                    dirs: mut found,
                } => {
                    // 目录下的路径相对于该文件夹；换成表内路径（附加目录带标签前缀）。
                    for file in &mut files {
                        *file = labelled(label, file);
                    }
                    for dir in &mut found {
                        *dir = labelled(label, dir);
                    }
                    // 文件没变、也没有新的目录时不更新：其下的变化已在这次查看之内（见
                    // `Probe::Covered`），新建的空目录也要记为遍历过。
                    let known = found.iter().all(|dir| base.dirs.contains(dir.as_str()));
                    if was_dir && !was_file && known && same_files(base, &full, &mut files) {
                        continue;
                    }
                    if was_file || was_dir {
                        removed.insert(full);
                    }
                    added.append(&mut files);
                    dirs.append(&mut found);
                }
                Probe::Missing => {
                    if was_file || was_dir {
                        removed.insert(full.clone());
                    }
                    missing.push(full);
                }
                Probe::Unlisted if was_file || was_dir => {
                    removed.insert(full);
                }
                Probe::Unlisted | Probe::Covered => {}
            }
        }
    }

    if removed.is_empty() && added.is_empty() && dirs.is_empty() {
        return Some(Patched {
            files: None,
            missing,
            rewalked: false,
            probes: probes_run,
        });
    }
    let files = merge(base, &removed, added, dirs);
    if files.len() > MAX_FILES {
        return whole(cancel);
    }
    Some(Patched {
        files: Some(files),
        missing,
        rewalked: false,
        probes: probes_run,
    })
}

/// 返回 `path` 属于哪个工作区目录及其相对路径：`0` 是根目录，`1 +` 是 `extra` 中的下标；不在任何
/// 目录下时为 `None`。
fn locate(root: &Path, extra: &[(String, PathBuf)], path: &Path) -> Option<(usize, String)> {
    if let Some(rel) = relative_in(root, path) {
        return Some((0, rel));
    }
    extra
        .iter()
        .enumerate()
        .find_map(|(i, (_, folder))| relative_in(folder, path).map(|rel| (i + 1, rel)))
}

/// 返回表内路径：附加目录中的路径以标签 `label` 加 `/` 开头，根目录的路径不变。
fn labelled(label: &str, path: &str) -> String {
    if label.is_empty() {
        path.to_owned()
    } else if path.is_empty() {
        label.to_owned()
    } else {
        format!("{label}/{path}")
    }
}

/// `base` 中目录 `dir` 下的文件是否正好是 `files`；`files` 会被排序。
fn same_files(base: &Files, dir: &str, files: &mut [String]) -> bool {
    files.sort_by(|a, b| path_order(a, b));
    let mut inside = base
        .paths
        .iter()
        .filter(|path| path.strip_prefix(dir).is_some_and(|r| r.starts_with('/')));
    files
        .iter()
        .all(|file| inside.next() == Some(file.as_str()))
        && inside.next().is_none()
}

/// 返回新表：从 `base` 中去掉 `removed`（连同它们下面的内容），加上 `added` 和遍历过的 `dirs`，
/// 仍按 [`path_order`] 排序。
fn merge(
    base: &Files,
    removed: &HashSet<String>,
    mut added: Vec<String>,
    dirs: Vec<String>,
) -> Files {
    // 路径本身或它所在的某一级目录在 `removed` 中。
    let gone = |path: &str| {
        !removed.is_empty()
            && (removed.contains(path)
                || path
                    .match_indices('/')
                    .any(|(i, _)| removed.contains(&path[..i])))
    };

    added.sort_by(|a, b| path_order(a, b));
    added.dedup();
    // 按上限预留，建好后去掉多余的容量：新表会一直留着，不能带着去掉的路径和扩容的余量。
    let mut files = Files {
        layers: base.layers,
        failed: base.failed,
        dirs: DirSet::new(
            base.dirs
                .iter()
                .filter(|dir| !gone(dir))
                .chain(dirs.iter().map(String::as_str)),
        ),
        ..Files::with_capacity(
            base.paths.text.len() + added.iter().map(String::len).sum::<usize>(),
            base.len() + added.len(),
        )
    };

    let mut fresh = added.iter().peekable();
    for path in base.paths.iter() {
        if gone(path) {
            continue;
        }
        while let Some(next) = fresh.next_if(|a| path_order(a, path).is_lt()) {
            files.push(next);
        }
        // 重新收录的目录里原本就有的文件：以 `base` 中的为准，跳过 `added` 中的重复项。
        fresh.next_if(|a| *a == path);
        files.push(path);
    }
    for path in fresh {
        files.push(path);
    }
    files.paths.shrink_to_fit();
    files.names.shrink_to_fit();
    files
}

/// 比较两条路径在文件表中的先后顺序：先比较逐字符转小写后的路径（`a.txt` 和 `Cargo.toml`
/// 按字母排在一起），只差大小写时再按原样比较，因此是全序，二分查找能找到确切的那一项。
///
/// 建表时要比较几百万次，所以先逐字节比较 ASCII 的小写形式，碰到非 ASCII 的字节时两边都正好
/// 在字符边界上，从这里起改为逐字符比较，结果与全程逐字符比较相同。用 `char::to_lowercase`
/// 而不用 `str::to_lowercase`：后者会把词尾的 Σ 转成 ς，得到的顺序不一致。
pub(super) fn path_order(a: &str, b: &str) -> std::cmp::Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    for (i, (&p, &q)) in x.iter().zip(y).enumerate() {
        if !p.is_ascii() || !q.is_ascii() {
            return a[i..]
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(b[i..].chars().flat_map(char::to_lowercase))
                .then_with(|| a.cmp(b));
        }
        let (p, q) = (p.to_ascii_lowercase(), q.to_ascii_lowercase());
        if p != q {
            return p.cmp(&q);
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}

/// 收录远端主机上目录 `root` 中的文件：由远端的服务进程遍历（规则与本机的遍历相同），一次
/// 往返。超过 `limit` 个时按路径的顺序收录前 `limit` 个。没能列出时文件表为空，并记下失败。
fn collect_remote(root: &Path, limit: usize, cancel: &AtomicBool) -> Files {
    let listed = probe_remote(root, &[String::new()], None, cancel);
    let Some(Probe::Dir { files, dirs }) = listed.and_then(|mut found| found.pop()) else {
        return Files {
            failed: !cancel.load(Ordering::Relaxed),
            ..Files::default()
        };
    };
    let files: Packed = files.iter().map(String::as_str).collect();
    let mut table = Files::sorted(&files, limit);
    table.dirs = DirSet::new(dirs.iter().map(String::as_str));
    table
}

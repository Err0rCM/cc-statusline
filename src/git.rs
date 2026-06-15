use std::process::Command;

/// 一次 collect：info（branch/dirty/ahead/behind）+ diff（numstat 增删）
/// info 用单次 `git status --porcelain=v2 -b`，diff 用 `git diff --numstat`，共 2 进程
pub struct GitState {
    pub info: Option<String>,
    pub diff: Option<(u32, u32)>,
}

pub fn collect(dir: &str) -> GitState {
    GitState {
        info: info(dir),
        diff: diff_stat(dir),
    }
}

/// 🌿 branch ●↑N↓N（git status --porcelain=v2 -b 一次拿 branch/dirty/ahead/behind）
fn info(dir: &str) -> Option<String> {
    let out = run(dir, &["status", "--porcelain=v2", "-b"])?;
    let mut branch: Option<String> = None;
    let mut ahead = 0u32;
    let mut behind = 0u32;
    let mut dirty = false;
    for line in out.lines() {
        if let Some(b) = line.strip_prefix("# branch.head ") {
            if b != "(detached)" {
                branch = Some(b.to_string());
            }
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            let mut it = ab.split_whitespace();
            if let Some(a) = it.next().and_then(|s| s.strip_prefix('+')) {
                ahead = a.parse().unwrap_or(0);
            }
            if let Some(b) = it.next().and_then(|s| s.strip_prefix('-')) {
                behind = b.parse().unwrap_or(0);
            }
        } else if !line.is_empty() && !line.starts_with('#') {
            dirty = true; // 非 # 头行 = 改动条目（排除 branch.oid/upstream 等）
        }
    }
    let branch = branch?;
    Some(format_git_state(&branch, dirty, ahead, behind))
}

/// 🌿 branch ● ↑ N ↓ N
/// ↑/↓ 与数字间留空格——窄符号紧贴数字视觉粘连（↑3 → ↑ 3）
fn format_git_state(branch: &str, dirty: bool, ahead: u32, behind: u32) -> String {
    let mut s = format!("🌿 {}", branch);
    if dirty {
        s.push_str(" ●");
    }
    if ahead > 0 {
        s.push_str(&format!(" ↑ {}", ahead));
    }
    if behind > 0 {
        s.push_str(&format!(" ↓ {}", behind));
    }
    s
}

/// 未提交改动 (added, deleted)：git diff --numstat 累加（saturating 防溢出）
fn diff_stat(dir: &str) -> Option<(u32, u32)> {
    let s = run(dir, &["diff", "HEAD", "--numstat"])?;
    let mut added = 0u32;
    let mut deleted = 0u32;
    for line in s.lines() {
        let mut it = line.split_whitespace();
        let a = it.next().unwrap_or("");
        let d = it.next().unwrap_or("");
        if a == "-" || d == "-" {
            continue; // binary
        }
        if let Ok(v) = a.parse::<u32>() {
            added = added.saturating_add(v);
        }
        if let Ok(v) = d.parse::<u32>() {
            deleted = deleted.saturating_add(v);
        }
    }
    Some((added, deleted))
}

fn run(dir: &str, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok() // 零拷贝（合法 UTF-8 直接接管 Vec）
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_ahead_arrow_space() {
        // ↑ 与数字间空格（↑3 视觉粘连）；● 与 ↑ 间仍单空格
        assert_eq!(format_git_state("main", true, 3, 0), "🌿 main ● ↑ 3");
    }

    #[test]
    fn clean_ahead() {
        assert_eq!(format_git_state("main", false, 3, 0), "🌿 main ↑ 3");
    }

    #[test]
    fn dirty_only() {
        assert_eq!(format_git_state("main", true, 0, 0), "🌿 main ●");
    }

    #[test]
    fn dirty_ahead_behind() {
        assert_eq!(format_git_state("main", true, 3, 2), "🌿 main ● ↑ 3 ↓ 2");
    }
}

//! サンプルの名前の解決（language.md §8.7）。
//!
//! `sample("...")` の文字列は 2 通りに読む。
//! - **パス**：`.wav` で終わるか、`/` `./` `../` `~` で始まるもの。文書のフォルダからの相対パス（今までどおり）
//! - **名前**：`[サンプル集/]フォルダ[:番号]`（例：`bd:3`、`dirt/bd:3`）。探索パスの中からフォルダを探し、
//!   中の WAV を名前順に並べた番号のファイルを使う。番号はファイル数で割った余り（Tidal と同じ）。省略は 0
//!
//! 探索パス（上が優先）：
//! 1. 文書の `samples: "..."`（文書のフォルダからの相対パス。`~/` も可）
//! 2. 環境変数 `STATER_SAMPLES`（`:` 区切り。Windows は `;`）
//! 3. 標準の置き場所（`standard_dir()`）の下の各フォルダ（`stater samples install` がここに入れる）
//! 4. SuperDirt の Dirt-Samples（入っていれば。サンプル集の名前は `dirt`）
//!
//! 1 と 2 のフォルダは、それ自体が「サンプル集」（中にサンプルのフォルダが並ぶ）。名前はフォルダ名。

use std::path::{Path, PathBuf};

/// 標準の置き場所
pub fn standard_dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("STATER_SAMPLES_HOME") {
        if !p.is_empty() {
            return Some(PathBuf::from(p));
        }
    }
    let home = home()?;
    if cfg!(target_os = "macos") {
        Some(home.join("Library/Application Support/Stater/samples"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Stater").join("samples"))
    } else {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
        Some(data.join("stater/samples"))
    }
}

/// SuperDirt（SuperCollider の Quark）が入れた Dirt-Samples
pub fn superdirt_dir() -> Option<PathBuf> {
    let home = home()?;
    let p = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/SuperCollider/downloaded-quarks/Dirt-Samples")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("SuperCollider/downloaded-quarks/Dirt-Samples")
    } else {
        home.join(".local/share/SuperCollider/downloaded-quarks/Dirt-Samples")
    };
    p.is_dir().then_some(p)
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

fn expand(dir: &str, base: &Path) -> PathBuf {
    if let Some(rest) = dir.strip_prefix("~/") {
        if let Some(h) = home() {
            return h.join(rest);
        }
    }
    let p = Path::new(dir);
    if p.is_absolute() { p.to_path_buf() } else { base.join(p) }
}

/// サンプル集（中にサンプルのフォルダが並ぶフォルダ）
#[derive(Debug, Clone, PartialEq)]
pub struct Collection {
    pub name: String,
    pub path: PathBuf,
    /// どこから来たか（一覧の表示用）："samples:" / "STATER_SAMPLES" / "standard" / "superdirt"
    pub origin: &'static str,
}

/// サンプルの探し方。文書のフォルダと、文書の `samples:` を持つ
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleLocator {
    pub base_dir: PathBuf,
    pub dirs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ResolveError {
    /// パスとして書いたファイルがない
    NoFile(PathBuf),
    /// その名前のフォルダがどのサンプル集にもない（`suggestion` は似た名前）
    NoFolder { name: String, suggestion: Option<String> },
    /// サンプル集の名前が見つからない
    NoCollection { name: String, known: Vec<String> },
    /// フォルダはあるが WAV がない
    Empty(PathBuf),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::NoFile(p) => write!(f, "sample file not found: {}", p.display()),
            ResolveError::NoFolder { name, suggestion } => {
                write!(f, "no sample folder '{name}' in the sample paths")?;
                if let Some(s) = suggestion {
                    write!(f, " (did you mean '{s}'?)")?;
                }
                write!(f, ". Install Dirt-Samples with `stater samples install dirt`, or add a folder with `samples: \"...\"`")
            }
            ResolveError::NoCollection { name, known } => {
                write!(f, "no sample collection '{name}'")?;
                if !known.is_empty() {
                    write!(f, " (available: {})", known.join(", "))?;
                }
                Ok(())
            }
            ResolveError::Empty(p) => write!(f, "no .wav files in {}", p.display()),
        }
    }
}

/// パスとして書いたか
pub fn is_path(spec: &str) -> bool {
    spec.to_ascii_lowercase().ends_with(".wav")
        || spec.starts_with('/')
        || spec.starts_with("./")
        || spec.starts_with("../")
        || spec.starts_with('~')
        || spec.contains('\\')
}

/// `[サンプル集/]フォルダ[:番号]` を分ける
pub fn parse_name(spec: &str) -> (Option<&str>, &str, usize) {
    let (coll, rest) = match spec.split_once('/') {
        Some((c, r)) => (Some(c), r),
        None => (None, spec),
    };
    let (folder, index) = match rest.rsplit_once(':') {
        Some((f, n)) => match n.trim().parse::<usize>() {
            Ok(i) => (f, i),
            Err(_) => (rest, 0),
        },
        None => (rest, 0),
    };
    (coll, folder, index)
}

impl SampleLocator {
    pub fn new(base_dir: PathBuf, dirs: Vec<String>) -> Self {
        SampleLocator { base_dir, dirs }
    }

    /// 探索パスのサンプル集（上が優先）
    pub fn collections(&self) -> Vec<Collection> {
        let mut out = Vec::new();
        let mut push = |path: PathBuf, origin: &'static str, name: Option<&str>| {
            if !path.is_dir() || out.iter().any(|c: &Collection| c.path == path) {
                return;
            }
            let name = name.map(str::to_string).unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            out.push(Collection { name, path, origin });
        };
        for d in &self.dirs {
            push(expand(d, &self.base_dir), "samples:", None);
        }
        if let Ok(env) = std::env::var("STATER_SAMPLES") {
            let sep = if cfg!(windows) { ';' } else { ':' };
            for d in env.split(sep).filter(|d| !d.is_empty()) {
                push(expand(d, &self.base_dir), "STATER_SAMPLES", None);
            }
        }
        if let Some(std_dir) = standard_dir() {
            let mut subs: Vec<PathBuf> = std::fs::read_dir(&std_dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
                .collect();
            subs.sort();
            for s in subs {
                push(s, "standard", None);
            }
        }
        if let Some(sd) = superdirt_dir() {
            push(sd, "superdirt", Some("dirt"));
        }
        out
    }

    /// サンプルの文字列をファイルにする
    pub fn resolve(&self, spec: &str) -> Result<PathBuf, ResolveError> {
        if is_path(spec) {
            let p = expand(spec, &self.base_dir);
            return if p.is_file() { Ok(p) } else { Err(ResolveError::NoFile(p)) };
        }
        let (coll, folder, index) = parse_name(spec);
        let colls = self.collections();
        let candidates: Vec<&Collection> = match coll {
            Some(c) => {
                let v: Vec<&Collection> = colls.iter().filter(|x| x.name == c).collect();
                if v.is_empty() {
                    return Err(ResolveError::NoCollection { name: c.into(), known: colls.iter().map(|x| x.name.clone()).collect() });
                }
                v
            }
            None => colls.iter().collect(),
        };
        for c in &candidates {
            let dir = c.path.join(folder);
            if dir.is_dir() {
                let files = wav_files(&dir);
                if files.is_empty() {
                    return Err(ResolveError::Empty(dir));
                }
                return Ok(files[index % files.len()].clone());
            }
        }
        let names: Vec<String> = candidates.iter().flat_map(|c| folder_names(&c.path)).collect();
        Err(ResolveError::NoFolder { name: folder.into(), suggestion: closest(folder, &names) })
    }
}

/// フォルダの中の WAV（名前順）
pub fn wav_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")))
        .collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_os_string()));
    v
}

/// サンプル集の中のフォルダ名（名前順）
pub fn folder_names(coll: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(coll)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    v.sort();
    v
}

fn closest(name: &str, names: &[String]) -> Option<String> {
    let d = |a: &str, b: &str| {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() {
            let mut cur = vec![i; b.len() + 1];
            for j in 1..=b.len() {
                cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            }
            prev = cur;
        }
        prev[b.len()]
    };
    names
        .iter()
        .map(|n| (d(name, n), n))
        .filter(|(dist, n)| *dist <= 2.max(name.len() / 3) && *dist < n.len().max(name.len()))
        .min_by_key(|(dist, _)| *dist)
        .map(|(_, n)| n.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> (tempfile_dir::Dir, SampleLocator) {
        let t = tempfile_dir::Dir::new("stater-samples");
        let mine = t.path().join("mine");
        for (folder, files) in [("bd", vec!["b.wav", "a.wav", "c.WAV", "notes.txt"]), ("sn", vec!["s.wav"]), ("empty", vec![])] {
            std::fs::create_dir_all(mine.join(folder)).unwrap();
            for f in files {
                std::fs::write(mine.join(folder).join(f), b"").unwrap();
            }
        }
        std::fs::write(t.path().join("local.wav"), b"").unwrap();
        let loc = SampleLocator::new(t.path().to_path_buf(), vec!["mine".into()]);
        (t, loc)
    }

    #[test]
    fn names_and_paths() {
        assert!(is_path("samples/claps/clap01.wav"));
        assert!(is_path("./kit/x.WAV"));
        assert!(!is_path("bd:3"));
        assert!(!is_path("dirt/bd:3"));
        assert_eq!(parse_name("bd:3"), (None, "bd", 3));
        assert_eq!(parse_name("dirt/bd"), (Some("dirt"), "bd", 0));
        assert_eq!(parse_name("808:x"), (None, "808:x", 0));
    }

    #[test]
    fn resolves_index_in_name_order_with_wrap() {
        let (_t, loc) = kit();
        let name = |s: &str| loc.resolve(s).unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name("bd"), "a.wav");
        assert_eq!(name("bd:1"), "b.wav");
        assert_eq!(name("bd:2"), "c.WAV");
        assert_eq!(name("bd:3"), "a.wav"); // 余りで回る
        assert_eq!(name("mine/sn"), "s.wav");
        assert_eq!(name("local.wav"), "local.wav");
    }

    #[test]
    fn errors_explain_what_is_missing() {
        let (_t, loc) = kit();
        assert!(matches!(loc.resolve("bdd"), Err(ResolveError::NoFolder { suggestion: Some(s), .. }) if s == "bd"));
        assert!(matches!(loc.resolve("empty:1"), Err(ResolveError::Empty(_))));
        assert!(matches!(loc.resolve("nope/bd"), Err(ResolveError::NoCollection { .. })));
        assert!(matches!(loc.resolve("gone.wav"), Err(ResolveError::NoFile(_))));
    }

    /// テスト用の一時フォルダ（外部クレートを使わない）
    mod tempfile_dir {
        pub struct Dir(std::path::PathBuf);
        impl Dir {
            pub fn new(prefix: &str) -> Dir {
                use std::sync::atomic::{AtomicU32, Ordering};
                static N: AtomicU32 = AtomicU32::new(0);
                let p = std::env::temp_dir().join(format!("{prefix}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
                std::fs::create_dir_all(&p).unwrap();
                Dir(p)
            }
            pub fn path(&self) -> &std::path::Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}

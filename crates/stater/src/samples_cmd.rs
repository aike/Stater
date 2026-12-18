//! `stater samples ...`：サンプル集のインストールと一覧（language.md §8.7）

use std::path::PathBuf;
use std::process::Command;

use stater_core::samples::{self, SampleLocator};

/// 名前だけでインストールできるサンプル集
const KNOWN: &[(&str, &str, &str)] = &[(
    "dirt",
    "https://github.com/tidalcycles/Dirt-Samples.git",
    "TidalCycles / SuperDirt default samples (bd, sn, hh, ...; about 200 folders)",
)];

const USAGE: &str = "usage:
  stater samples install dirt            download Dirt-Samples (git clone) into the standard folder
  stater samples install <name> <git-url> download another sample collection
  stater samples list                    show the sample collections Stater searches, in order
  stater samples list <collection>       show the folders in a collection and their file counts
  stater samples path                    print the standard folder";

pub fn run(args: &[String]) -> anyhow::Result<()> {
    match args.first().map(String::as_str) {
        Some("install") => install(&args[1..]),
        Some("list") => list(args.get(1).map(String::as_str)),
        Some("path") => {
            println!("{}", standard()?.display());
            Ok(())
        }
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    }
}

fn standard() -> anyhow::Result<PathBuf> {
    samples::standard_dir().ok_or_else(|| anyhow::anyhow!("cannot find the home folder (set STATER_SAMPLES_HOME)"))
}

fn install(args: &[String]) -> anyhow::Result<()> {
    let (name, url) = match args {
        [name] => match KNOWN.iter().find(|k| k.0 == name) {
            Some(k) => (k.0.to_string(), k.1.to_string()),
            None => {
                let known: Vec<&str> = KNOWN.iter().map(|k| k.0).collect();
                anyhow::bail!("unknown sample collection '{name}' (known: {}; or give a git URL: stater samples install <name> <git-url>)", known.join(", "));
            }
        },
        [name, url] => (name.clone(), url.clone()),
        _ => anyhow::bail!("{USAGE}"),
    };
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        anyhow::bail!("invalid collection name '{name}'");
    }
    let dest = standard()?.join(&name);
    if dest.exists() {
        println!("'{name}' is already installed at {}", dest.display());
        println!("to update it: git -C \"{}\" pull", dest.display());
        return Ok(());
    }
    if name == "dirt" {
        if let Some(sd) = samples::superdirt_dir() {
            println!("note: SuperDirt's Dirt-Samples is already present at {}", sd.display());
            println!("      Stater uses it as 'dirt' without installing. Installing a separate copy anyway.");
        }
    }
    std::fs::create_dir_all(dest.parent().unwrap())?;
    println!("downloading {url}\n         -> {}", dest.display());
    let status = Command::new("git")
        .args(["clone", "--depth", "1", &url])
        .arg(&dest)
        .status()
        .map_err(|e| anyhow::anyhow!("could not run git ({e}). Install git, or download {url} yourself and unpack it as {}", dest.display()))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&dest);
        anyhow::bail!("git clone failed ({status})");
    }
    // 履歴は要らない（容量を減らす）
    let _ = std::fs::remove_dir_all(dest.join(".git"));
    let folders = samples::folder_names(&dest).len();
    println!("installed '{name}': {folders} folders. Use them as sample(\"bd:3\") or sample(\"{name}/bd:3\").");
    Ok(())
}

fn list(collection: Option<&str>) -> anyhow::Result<()> {
    let loc = SampleLocator::new(std::env::current_dir()?, Vec::new());
    let colls = loc.collections();
    match collection {
        None => {
            println!("sample collections, searched in this order (a document's `samples:` folders come first):");
            if colls.is_empty() {
                println!("  (none) — install Dirt-Samples with: stater samples install dirt");
            }
            for c in &colls {
                println!("  {:<10} {:>4} folders  {}  [{}]", c.name, samples::folder_names(&c.path).len(), c.path.display(), c.origin);
            }
            println!("standard folder: {}", standard()?.display());
        }
        Some(name) => {
            let c = colls.iter().find(|c| c.name == name).ok_or_else(|| anyhow::anyhow!("no sample collection '{name}'"))?;
            let rows: Vec<String> = samples::folder_names(&c.path)
                .iter()
                .map(|f| format!("{f}({})", samples::wav_files(&c.path.join(f)).len()))
                .collect();
            println!("{} ({} folders, name(files)):", c.path.display(), rows.len());
            for chunk in rows.chunks(6) {
                println!("  {}", chunk.iter().map(|r| format!("{r:<16}")).collect::<String>().trim_end());
            }
        }
    }
    Ok(())
}

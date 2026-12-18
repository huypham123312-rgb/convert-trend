use crate::error::{Result, VertexError};
use crate::format::Format;
use crate::options::{CollisionPolicy, Options};
use std::path::{Path, PathBuf};

pub fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Normalize file URLs at the IPC boundary, with percent decoding by a URL parser.
pub fn ipc_path(raw: &str) -> std::result::Result<PathBuf, String> {
    if raw
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
    {
        let path = url::Url::parse(raw)
            .map_err(|e| e.to_string())?
            .to_file_path()
            .map_err(|_| "Invalid file URL".to_string())?;
        if path.as_os_str().as_encoded_bytes().contains(&0) {
            return Err("Invalid NUL character in file URL".into());
        }
        Ok(path)
    } else if raw.is_empty() || raw.contains('\0') {
        Err("Invalid empty path or NUL character".into())
    } else {
        Ok(PathBuf::from(raw))
    }
}

/// Includes symlinks and hard links when both paths exist.
pub fn same_file(a: &Path, b: &Path) -> bool {
    same_file::is_same_file(a, b).unwrap_or(false)
}

fn existing_file_matches(input: &Path, output: &Path) -> Result<bool> {
    match same_file::is_same_file(input, output) {
        Ok(same) => Ok(same),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(VertexError::Io {
            path: output.into(),
            source,
        }),
    }
}

pub fn ensure_distinct(input: &Path, output: &Path) -> Result<()> {
    if existing_file_matches(input, output)? {
        return Err(VertexError::InvalidOptions(
            "Input and output must be different files".into(),
        ));
    }
    Ok(())
}

fn safe_stem(input: &Path) -> std::ffi::OsString {
    use std::ffi::OsStr;
    let stem = input.file_stem().unwrap_or(OsStr::new("output"));
    let stem = if Format::from_path_extension(input) == Some(Format::TarGz)
        && input
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gz"))
    {
        Path::new(stem).file_stem().unwrap_or(stem)
    } else {
        stem
    };
    let Some(stem) = stem.to_str() else {
        return stem.to_owned();
    };
    let mut stem: String = stem
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    stem.truncate(stem.trim_end_matches(['.', ' ']).len());
    if stem.is_empty() {
        stem.push_str("output");
    }
    let base = stem.split('.').next().unwrap_or("");
    let reserved = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|r| base.eq_ignore_ascii_case(r))
        || base.get(..3).is_some_and(|prefix| {
            (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
                && matches!(
                    &base[3..],
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
        });
    if reserved {
        stem.insert(0, '_');
    }
    stem.into()
}

// A dangling symlink still occupies its directory entry for no-clobber publication.
fn entry_exists(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(VertexError::Io {
            path: path.into(),
            source,
        }),
    }
}

/// This chooses a name, not a reservation. Publishing must still use an atomic
/// no-clobber operation and retry on AlreadyExists for RenameWithSuffix.
pub fn resolve_target_path(input: &Path, format: Format, opts: &Options) -> Result<PathBuf> {
    let directory = opts
        .output_dir
        .as_deref()
        .filter(|p| !p.as_os_str().is_empty() && !p.to_string_lossy().trim().is_empty())
        .unwrap_or_else(|| parent_dir(input));
    std::fs::create_dir_all(directory).map_err(|source| VertexError::Io {
        path: directory.to_path_buf(),
        source,
    })?;
    let stem = safe_stem(input);
    let ext = format.extension();
    let mut name = stem.clone();
    name.push(".");
    name.push(ext);
    let mut candidate = directory.join(name);
    if !entry_exists(&candidate)? {
        return Ok(candidate);
    }
    let is_input = existing_file_matches(input, &candidate)?;
    if !is_input {
        match opts.collision_policy {
            CollisionPolicy::Overwrite => return Ok(candidate),
            CollisionPolicy::FailIfExists => {
                return Err(VertexError::Io {
                    path: candidate,
                    source: std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "Target already exists",
                    ),
                })
            }
            CollisionPolicy::RenameWithSuffix => {}
        }
    }
    for counter in 1u64.. {
        let mut name = stem.clone();
        name.push(format!(" ({counter}).{ext}"));
        candidate.set_file_name(name);
        if !entry_exists(&candidate)? {
            return Ok(candidate);
        }
    }
    unreachable!()
}

/// Where a converter that yields one file per page (PDF → images) puts the
/// pages, beside its normal single `output`.
pub fn pages_dir(output: &Path) -> PathBuf {
    let mut name = output.as_os_str().to_owned();
    name.push(".pages");
    PathBuf::from(name)
}

/// Publishes a filled [`pages_dir`] as a new folder named after the input, with
/// each page renamed `<stem>-NN.ext`. Never merges into or replaces an existing
/// folder: a taken name always moves on to `<stem> (N)`.
pub fn publish_pages(input: &Path, pages: &Path, opts: &Options) -> Result<PathBuf> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| VertexError::Io { path, source }
    };
    let directory = opts
        .output_dir
        .as_deref()
        .filter(|p| !p.as_os_str().is_empty() && !p.to_string_lossy().trim().is_empty())
        .unwrap_or_else(|| parent_dir(input));
    let stem = safe_stem(input).to_string_lossy().into_owned();
    let mut files: Vec<PathBuf> = std::fs::read_dir(pages)
        .map_err(io(pages))?
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    let width = files.len().to_string().len().max(2);
    for (index, file) in files.iter().enumerate() {
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("png");
        let renamed = pages.join(format!("{stem}-{:0width$}.{ext}", index + 1));
        std::fs::rename(file, &renamed).map_err(io(file))?;
    }
    for counter in 0u64.. {
        let name = if counter == 0 {
            stem.clone()
        } else {
            format!("{stem} ({counter})")
        };
        let candidate = directory.join(name);
        if entry_exists(&candidate)? {
            continue;
        }
        if opts.collision_policy == crate::CollisionPolicy::FailIfExists && counter > 0 {
            break;
        }
        // Renaming onto an existing folder fails, so a racing creator is safe.
        match std::fs::rename(pages, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(_) if entry_exists(&candidate)? => continue,
            Err(source) => return Err(VertexError::Io { path: candidate, source }),
        }
    }
    Err(VertexError::Io {
        path: directory.join(&stem),
        source: std::io::Error::new(std::io::ErrorKind::AlreadyExists, "Target already exists"),
    })
}

/// Temporary output owns cleanup on every error, cancellation and unwind.
pub fn stage_output(output: &Path) -> Result<tempfile::TempPath> {
    tempfile::Builder::new()
        .prefix(".vertex-")
        .suffix(&format!(
            ".{}",
            Format::from_path_extension(output)
                .map(|f| f.extension())
                .or_else(|| output.extension().and_then(|s| s.to_str()))
                .unwrap_or("tmp")
        ))
        .tempfile_in(parent_dir(output))
        .map(|file| file.into_temp_path())
        .map_err(|source| VertexError::Io {
            path: output.to_path_buf(),
            source,
        })
}

pub fn publish_exact(staged: tempfile::TempPath, output: &Path) -> Result<()> {
    staged.persist(output).map_err(|e| VertexError::Io {
        path: output.to_path_buf(),
        source: e.error,
    })
}

/// Keep native non-UTF8 paths intact; only strip local extended-length prefixes
/// for APIs (FFmpeg/Explorer) that misinterpret them as URL schemes.
pub fn external_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if let Some(Component::Prefix(prefix)) = path.components().next() {
            if let Prefix::VerbatimDisk(letter) = prefix.kind() {
                let mut normal = PathBuf::with_capacity(path.as_os_str().len());
                normal.push(format!("{}:\\", char::from(letter)));
                for c in path.components().skip(1) {
                    if !matches!(c, Component::RootDir) {
                        normal.push(c.as_os_str());
                    }
                }
                return normal;
            }
        }
    }
    path.to_path_buf()
}

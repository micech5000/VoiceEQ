use anyhow::{Context, Result, ensure};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub fn is_mp3(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
}

fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    let mut a = File::open(a)?;
    let mut b = File::open(b)?;
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let mut left = [0; 16384];
    let mut right = [0; 16384];
    loop {
        let n = a.read(&mut left)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
    }
}

pub fn import(dir: &Path, path: &Path) -> Result<PathBuf> {
    ensure!(is_mp3(path), "Выберите файл MP3");
    let name = path.file_name().context("Нет имени файла")?;
    fs::create_dir_all(dir)?;
    let mut dest = dir.join(name);
    let mut number = 1;
    while dest.try_exists()? {
        if dest == path || same_file(path, &dest)? {
            return Ok(dest);
        }
        number += 1;
        dest = dir.join(format!(
            "{} ({number}).mp3",
            path.file_stem().unwrap_or_default().to_string_lossy()
        ));
    }
    let mut source = File::open(path)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    io::copy(&mut source, &mut temp)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&dest)?;
    Ok(dest)
}

// Recover imports even if the program closed before eframe saved its settings.
pub fn restore(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut restored = Vec::new();
    let mut missing = 0;
    for old in files.iter() {
        let path = if old.parent() == Some(dir) {
            if !old.is_file() {
                continue;
            }
            old.clone()
        } else {
            import(dir, old).unwrap_or_else(|_| {
                missing += 1;
                old.clone()
            })
        };
        if !restored.contains(&path) {
            restored.push(path);
        }
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() && is_mp3(&path) && !restored.contains(&path) {
            found.push(path);
        }
    }
    found.sort();
    restored.extend(found);
    *files = restored;
    ensure!(
        missing == 0,
        "Не удалось скопировать старые MP3 ({missing}). Верните файлы на прежнее место и перезапустите VoiceEQ."
    );
    Ok(())
}

pub fn hide(dir: &Path, path: &Path) -> Result<()> {
    if path.parent() == Some(dir) && path.try_exists()? {
        let archive = dir.join("Removed");
        fs::create_dir_all(&archive)?;
        import(&archive, path)?;
        fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_recovers_and_keeps_same_named_clips() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("Sounds");
        let source = temp.path().join("Смех.MP3");
        fs::write(&source, b"first")?;
        let mut files = vec![source.clone()];
        restore(&dir, &mut files)?;
        assert_eq!(files[0], import(&dir, &source)?);
        fs::write(&source, b"other")?;
        let next = import(&dir, &source)?;
        fs::remove_file(&source)?;
        restore(&dir, &mut files)?;
        assert_eq!(files.len(), 2);
        assert_eq!(fs::read(&files[0])?, b"first");
        assert_eq!(fs::read(&next)?, b"other");
        hide(&dir, &next)?;
        restore(&dir, &mut files)?;
        assert_eq!(files.len(), 1);
        assert_eq!(
            fs::read(dir.join("Removed").join(next.file_name().unwrap()))?,
            b"other"
        );
        Ok(())
    }
}

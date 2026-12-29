//! Where Afterglow keeps its files. Setting AFTERGLOW_DATA to a folder keeps everything there instead,
//! which gives tests and demo mode a clean start without touching anyone's sign-in.
use std::path::PathBuf;

fn own() -> Option<PathBuf> { std::env::var_os("AFTERGLOW_DATA").filter(|d| !d.is_empty()).map(PathBuf::from) }

/// Settings, history and the sign-in.
pub fn config() -> Option<PathBuf> { own().map(|d| d.join("config")).or_else(|| Some(dirs::config_dir()?.join("afterglow"))) }
/// Covers and lists that can be fetched again.
pub fn cache() -> Option<PathBuf> { own().map(|d| d.join("cache")).or_else(|| Some(dirs::cache_dir()?.join("afterglow"))) }
/// What the hidden web player keeps for itself.
pub fn player() -> Option<PathBuf> { own().map(|d| d.join("player")).or_else(|| Some(dirs::data_local_dir()?.join("Afterglow").join("player"))) }

/// A big file that is only looked into here and there, such as a font: Windows brings in the parts
/// that are needed and may drop them again, instead of all of it sitting in memory.
pub fn mapped(path: &str) -> Option<&'static [u8]> {
    let file = std::fs::File::open(path).ok()?;
    // Safe as long as nobody shortens the file meanwhile; Windows doesn't allow that for a mapped file.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    Some(Box::leak(Box::new(map)))
}

// Covers and thumbnails (docs/spec.md, "Thumbnails").
//
// The Rust side decides *what* a model's cover is and reads the bytes; the frontend renders meshes
// with three.js, resizes images, and hands back a PNG that is cached here by key.
//
// The key is a hash of the model's file list (path, size, and content hash or modified time) and its
// pinned cover, so any change to the files or the pin gives a new key and a fresh thumbnail, and a
// model that is renamed or moved keeps its thumbnail.
//
// Cover order: the pinned file; the largest photo; a 3MF's embedded thumbnail; a render of the
// largest STL/OBJ/3MF; an embedded thumbnail from a G-code, .f3d or .blend file; nothing (icon).

use crate::error::{msg, AppResult};
use crate::gcode;
use crate::layout::{self, FileKind};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

/// Part of every thumbnail key. Bump it whenever the frontend's rendering changes (src/preview/),
/// or thumbnails cached by the old renderer keep being shown.
const THUMB_VERSION: &str = "thumb-v2";

/// Where a source file is: a file of a model in the store, or a file inside an inbox item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Loc {
    Store { model_id: i64, rel: String },
    Inbox { path: String, inner: String },
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// A photo: shown cropped to fill the tile.
    Image,
    /// A picture embedded in a 3MF, G-code, .f3d or .blend file: shown whole.
    Embedded,
    /// A mesh rendered by the frontend.
    Mesh,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub loc: Loc,
    pub kind: SourceKind,
    pub ext: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbPlan {
    pub key: String,
    /// The cached thumbnail's path, when there is one.
    pub cached: Option<String>,
    /// What to render when nothing is cached; None means no cover (the tile shows an icon).
    pub source: Option<Source>,
}

#[derive(Debug, Clone)]
pub struct FileInfo {
    pub rel: String,
    pub kind: FileKind,
    pub size: i64,
    /// Content hash for 3D files, modified time for the rest.
    pub stamp: String,
}

pub fn thumb_key<'a>(cover: Option<&str>, files: impl IntoIterator<Item = &'a FileInfo>) -> String {
    let mut parts: Vec<String> = files.into_iter().map(|f| format!("{}|{}|{}", f.rel, f.size, f.stamp)).collect();
    parts.sort();
    let mut hasher = blake3::Hasher::new();
    hasher.update(THUMB_VERSION.as_bytes());
    hasher.update(cover.unwrap_or("").as_bytes());
    for p in parts {
        hasher.update(b"\n");
        hasher.update(p.as_bytes());
    }
    hasher.finalize().to_hex()[..32].to_string()
}

/// The thumbnail key from the catalog's per-model signature (see catalog::list_models).
pub fn thumb_key_from_signature(cover: Option<&str>, signature: Option<&str>) -> String {
    let files: Vec<FileInfo> = signature
        .unwrap_or("")
        .split('\u{1e}')
        .filter(|s| !s.is_empty())
        .filter_map(|s| {
            let mut it = s.splitn(3, '|');
            Some(FileInfo {
                rel: it.next()?.to_string(),
                size: it.next()?.parse().ok()?,
                stamp: it.next()?.to_string(),
                kind: FileKind::Other,
            })
        })
        .collect();
    thumb_key(cover, &files)
}

fn ext_of(rel: &str) -> String {
    layout::extension(rel.rsplit('/').next().unwrap_or(rel))
}

/// Picks the cover in the spec's order. `has_embedded` is asked only when it matters.
pub fn choose_cover(files: &[FileInfo], pinned: Option<&str>, has_embedded: &mut dyn FnMut(&FileInfo) -> bool) -> Option<(String, SourceKind)> {
    let mut by_size: Vec<&FileInfo> = files.iter().collect();
    by_size.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.rel.cmp(&b.rel)));

    if let Some(f) = pinned.and_then(|p| files.iter().find(|f| f.rel == p)) {
        let kind = match f.kind {
            FileKind::Image => Some(SourceKind::Image),
            FileKind::Mesh => Some(SourceKind::Mesh),
            FileKind::Gcode | FileKind::Cad | FileKind::Source if has_embedded(f) => Some(SourceKind::Embedded),
            _ => None,
        };
        if let Some(kind) = kind {
            return Some((f.rel.clone(), kind));
        }
    }
    if let Some(f) = by_size.iter().find(|f| f.kind == FileKind::Image) {
        return Some((f.rel.clone(), SourceKind::Image));
    }
    for f in by_size.iter().filter(|f| ext_of(&f.rel) == "3mf") {
        if has_embedded(f) {
            return Some((f.rel.clone(), SourceKind::Embedded));
        }
    }
    if let Some(f) = by_size.iter().find(|f| f.kind == FileKind::Mesh) {
        return Some((f.rel.clone(), SourceKind::Mesh));
    }
    for f in by_size.iter().filter(|f| matches!(ext_of(&f.rel).as_str(), "gcode" | "f3d" | "blend")) {
        if has_embedded(f) {
            return Some((f.rel.clone(), SourceKind::Embedded));
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Reading sources

pub trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

/// A relative path that stays inside its folder: no "..", no root, no drive.
pub fn safe_rel(rel: &str) -> AppResult<PathBuf> {
    let p = Path::new(rel);
    if rel.is_empty() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(msg(format!("Not a safe relative path: {rel}")));
    }
    Ok(p.to_path_buf())
}

/// Opens a file of an inbox item: the item itself, a file in an item folder, or an entry in an item zip.
pub fn open_inbox(item: &Path, inner: &str) -> AppResult<Box<dyn ReadSeek>> {
    if item.is_dir() {
        return Ok(Box::new(fs::File::open(item.join(safe_rel(inner)?))?));
    }
    if layout::extension(&item.to_string_lossy()) == "zip" {
        let mut archive = zip::ZipArchive::new(fs::File::open(item)?).map_err(|e| msg(format!("zip: {e}")))?;
        let mut entry = archive.by_name(inner).map_err(|e| msg(format!("zip: {e}")))?;
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        return Ok(Box::new(Cursor::new(bytes)));
    }
    Ok(Box::new(fs::File::open(item)?))
}

pub fn read_all(mut r: Box<dyn ReadSeek>) -> AppResult<Vec<u8>> {
    let mut bytes = Vec::new();
    r.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The picture embedded in a file, as PNG or JPEG bytes, if it has one.
pub fn embedded_image(ext: &str, r: &mut dyn ReadSeek) -> AppResult<Option<Vec<u8>>> {
    match ext {
        "3mf" => zip_image(r, pick_3mf_thumbnail),
        "f3d" => zip_image(r, pick_f3d_preview),
        "gcode" => Ok(gcode::thumbnail(r)?),
        "blend" => blend_thumbnail(r),
        _ => Ok(None),
    }
}

fn is_image_name(name: &str) -> bool {
    matches!(layout::extension(name).as_str(), "png" | "jpg" | "jpeg")
}

/// 3MF: Metadata/thumbnail.png first (the 3MF convention), then Bambu's plate_1.png, then any other
/// picture under Metadata/ except Bambu's pick and top-down helper images.
fn pick_3mf_thumbnail(names: &[(String, u64)]) -> Option<String> {
    let lower = |s: &str| s.to_ascii_lowercase();
    for want in ["metadata/thumbnail.png", "metadata/thumbnail.jpg", "metadata/plate_1.png"] {
        if let Some((n, _)) = names.iter().find(|(n, _)| lower(n) == want) {
            return Some(n.clone());
        }
    }
    names
        .iter()
        .filter(|(n, _)| {
            let l = lower(n);
            l.starts_with("metadata/") && is_image_name(&l) && !l.contains("pick") && !l.contains("top_") && !l.contains("_small")
        })
        .max_by_key(|(_, size)| *size)
        .map(|(n, _)| n.clone())
}

/// .f3d: the largest picture in a Previews folder.
fn pick_f3d_preview(names: &[(String, u64)]) -> Option<String> {
    names
        .iter()
        .filter(|(n, _)| {
            let l = n.to_ascii_lowercase();
            (l.starts_with("previews/") || l.contains("/previews/")) && is_image_name(&l)
        })
        .max_by_key(|(_, size)| *size)
        .map(|(n, _)| n.clone())
}

fn zip_image(r: &mut dyn ReadSeek, pick: fn(&[(String, u64)]) -> Option<String>) -> AppResult<Option<Vec<u8>>> {
    let Ok(mut archive) = zip::ZipArchive::new(r) else { return Ok(None) };
    let names: Vec<(String, u64)> = (0..archive.len())
        .filter_map(|i| archive.by_index(i).ok().map(|e| (e.name().to_string(), e.size())))
        .collect();
    let Some(name) = pick(&names) else { return Ok(None) };
    let mut entry = archive.by_name(&name).map_err(|e| msg(format!("zip: {e}")))?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// An uncompressed .blend file's thumbnail: the TEST block holds width, height and RGBA rows
/// stored bottom-up. Compressed files (and the newer large-block header) have no readable
/// thumbnail here, and get the icon.
fn blend_thumbnail(r: &mut dyn ReadSeek) -> AppResult<Option<Vec<u8>>> {
    let mut head = [0u8; 12];
    if r.read_exact(&mut head).is_err() || &head[..7] != b"BLENDER" {
        return Ok(None);
    }
    let ptr = match head[7] {
        b'_' => 4,
        b'-' => 8,
        _ => return Ok(None),
    };
    let little = match head[8] {
        b'v' => true,
        b'V' => false,
        _ => return Ok(None),
    };
    let int = |b: &[u8]| {
        let a = [b[0], b[1], b[2], b[3]];
        if little { i32::from_le_bytes(a) } else { i32::from_be_bytes(a) }
    };
    let mut block = vec![0u8; 16 + ptr];
    for _ in 0..64 {
        if r.read_exact(&mut block).is_err() {
            return Ok(None);
        }
        let code = &block[..4];
        let len = int(&block[4..8]);
        if len < 0 {
            return Ok(None);
        }
        if code == b"TEST" {
            let mut dims = [0u8; 8];
            r.read_exact(&mut dims)?;
            let (w, h) = (int(&dims[..4]), int(&dims[4..]));
            if w <= 0 || h <= 0 || (w as i64) * (h as i64) * 4 + 8 > len as i64 || w > 4096 || h > 4096 {
                return Ok(None);
            }
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            r.read_exact(&mut pixels)?;
            return Ok(Some(encode_png(w as u32, h as u32, 4, &pixels, true)?));
        }
        if code == b"ENDB" {
            return Ok(None);
        }
        r.seek(SeekFrom::Current(len as i64))?;
    }
    Ok(None)
}

/// Encodes raw pixels (3 = RGB, 4 = RGBA channels) as PNG, optionally flipping rows.
pub fn encode_png(width: u32, height: u32, channels: u8, pixels: &[u8], flip: bool) -> io::Result<Vec<u8>> {
    let row = width as usize * channels as usize;
    let data: Vec<u8> = if flip { pixels.chunks(row).rev().flatten().copied().collect() } else { pixels.to_vec() };
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(if channels == 4 { png::ColorType::Rgba } else { png::ColorType::Rgb });
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        writer.write_image_data(&data).map_err(io::Error::other)?;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// The thumbnail cache

pub fn thumbs_dir() -> PathBuf {
    crate::paths::cache_dir().join("thumbs")
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 64 && key.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn cached_path(key: &str) -> Option<PathBuf> {
    if !valid_key(key) {
        return None;
    }
    let p = thumbs_dir().join(format!("{key}.png"));
    p.exists().then_some(p)
}

pub fn save_thumbnail(key: &str, png: &[u8]) -> AppResult<PathBuf> {
    if !valid_key(key) {
        return Err(msg("Bad thumbnail key"));
    }
    if png.len() < 8 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(msg("A thumbnail must be a PNG"));
    }
    let dir = thumbs_dir();
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{key}.png"));
    let tmp = dir.join(format!("{key}.png.tmp"));
    fs::write(&tmp, png)?;
    fs::rename(&tmp, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn f(rel: &str, size: i64) -> FileInfo {
        FileInfo { rel: rel.into(), kind: layout::kind_of(rel), size, stamp: "x".into() }
    }

    #[test]
    fn cover_order_follows_the_spec() {
        let none = &mut |_: &FileInfo| false;
        let all = &mut |_: &FileInfo| true;
        let files = vec![f("a.stl", 500), f("big.stl", 900), f("plate.3mf", 100), f("p.gcode", 50), f("small.png", 10), f("large.jpg", 20)];

        assert_eq!(choose_cover(&files, None, none), Some(("large.jpg".into(), SourceKind::Image)));
        assert_eq!(choose_cover(&files, Some("a.stl"), none), Some(("a.stl".into(), SourceKind::Mesh)));
        assert_eq!(choose_cover(&files, Some("gone.png"), none), Some(("large.jpg".into(), SourceKind::Image)));

        let no_photos: Vec<FileInfo> = files.iter().filter(|x| x.kind != FileKind::Image).cloned().collect();
        assert_eq!(choose_cover(&no_photos, None, all), Some(("plate.3mf".into(), SourceKind::Embedded)));
        assert_eq!(choose_cover(&no_photos, None, none), Some(("big.stl".into(), SourceKind::Mesh)));

        let only_gcode = vec![f("p.gcode", 50), f("notes.txt", 5)];
        assert_eq!(choose_cover(&only_gcode, None, all), Some(("p.gcode".into(), SourceKind::Embedded)));
        assert_eq!(choose_cover(&only_gcode, None, none), None);
    }

    #[test]
    fn keys_change_with_files_and_pin_but_not_order() {
        let a = vec![f("a.stl", 1), f("b.png", 2)];
        let b = vec![f("b.png", 2), f("a.stl", 1)];
        assert_eq!(thumb_key(None, &a), thumb_key(None, &b));
        assert_ne!(thumb_key(None, &a), thumb_key(Some("a.stl"), &a));
        assert_ne!(thumb_key(None, &a), thumb_key(None, &[f("a.stl", 3), f("b.png", 2)]));
        let sig = "a.stl|1|x\u{1e}b.png|2|x";
        assert_eq!(thumb_key_from_signature(None, Some(sig)), thumb_key(None, &a));
        assert!(valid_key(&thumb_key(None, &a)));
    }

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut out);
            for (name, data) in entries {
                z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(data).unwrap();
            }
            z.finish().unwrap();
        }
        out.into_inner()
    }

    #[test]
    fn finds_3mf_and_f3d_pictures() {
        let three = zip_bytes(&[("3D/3dmodel.model", b"<model/>"), ("Metadata/pick_1.png", b"pick"), ("Metadata/plate_1.png", b"plate")]);
        let got = embedded_image("3mf", &mut Cursor::new(three)).unwrap();
        assert_eq!(got.as_deref(), Some(&b"plate"[..]));

        let f3d = zip_bytes(&[("Design/Previews/small.png", b"s"), ("Design/Previews/large.png", b"larger")]);
        assert_eq!(embedded_image("f3d", &mut Cursor::new(f3d)).unwrap().as_deref(), Some(&b"larger"[..]));

        let plain = zip_bytes(&[("3D/3dmodel.model", b"<model/>")]);
        assert_eq!(embedded_image("3mf", &mut Cursor::new(plain)).unwrap(), None);
    }

    #[test]
    fn reads_an_uncompressed_blend_thumbnail() {
        // Header, a REND block to skip, then TEST with a 2×2 RGBA picture, then ENDB.
        let mut b = Vec::new();
        b.extend_from_slice(b"BLENDER-v300");
        let block = |b: &mut Vec<u8>, code: &[u8], data: &[u8]| {
            b.extend_from_slice(code);
            b.extend_from_slice(&(data.len() as i32).to_le_bytes());
            b.extend_from_slice(&[0u8; 8]); // old pointer (8 bytes)
            b.extend_from_slice(&[0u8; 8]); // sdna index, count
            b.extend_from_slice(data);
        };
        block(&mut b, b"REND", &[1, 2, 3, 4]);
        let mut test = Vec::new();
        test.extend_from_slice(&2i32.to_le_bytes());
        test.extend_from_slice(&2i32.to_le_bytes());
        test.extend_from_slice(&[255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 255]);
        block(&mut b, b"TEST", &test);
        block(&mut b, b"ENDB", &[]);
        let png = embedded_image("blend", &mut Cursor::new(b)).unwrap().unwrap();
        assert_eq!(&png[..4], b"\x89PNG");

        assert_eq!(embedded_image("blend", &mut Cursor::new(b"\x28\xb5\x2f\xfd compressed".to_vec())).unwrap(), None);
    }

    #[test]
    fn unsafe_relative_paths_are_refused() {
        assert!(safe_rel("parts/a.stl").is_ok());
        assert!(safe_rel("../a.stl").is_err());
        assert!(safe_rel("C:\\a.stl").is_err());
        assert!(safe_rel("").is_err());
    }
}

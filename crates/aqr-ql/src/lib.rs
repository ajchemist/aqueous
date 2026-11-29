//! What an Aqueous archive holds, for a viewer that cannot run `aqr` (aqr-mac's Quick Look
//! extension, in a sandbox that hides the app's own `aqr`): its tree, of C calls.
//!
//! The tree is of the archive's metadata blocks alone ([`aqr_archive::open_indexed`]), as
//! `aqr -t -q` reads it: quick where the archive is on a slow volume. The sizes of the files
//! take their formula blocks too ([`aqr_archive::Archive::sized`]), as `aqr -t PATH` reads
//! them: asked for apart.
//!
//! Entry 0 is the root; the children of each are sorted (directories first, then by name, its
//! digits as numbers) and a directory's `size` and `files` are the sums under it, so a viewer
//! asks for no more than the rows it shows. An archive of a single file is one entry `<Unnamed>`.

use std::cmp::Ordering;
use std::ffi::{CStr, CString, c_char};
use std::path::Path;

use aqr_archive::{EntryNode, NoModules, Payload, name_bytes};

pub const DIR: u8 = 0;
pub const FILE: u8 = 1;
pub const LINK: u8 = 2;
pub const OTHER: u8 = 3;

/// One entry, as C sees it; its strings live as long as the [`Listing`].
#[repr(C)]
pub struct AqrQlEntry {
    pub name: *const c_char,
    /// of a link alone, else null
    pub target: *const c_char,
    /// a file's (with sizes), or the sum under a directory
    pub size: u64,
    /// the files under a directory
    pub files: u64,
    /// seconds since 1970, UTC, where `has_mtime`
    pub mtime: i64,
    pub has_mtime: bool,
    pub kind: u8,
}

#[derive(Default)]
pub struct Listing {
    entries: Vec<AqrQlEntry>,
    strings: Vec<CString>,
    kids: Vec<u32>,
    spans: Vec<(u32, u32)>,
    totals: [u64; 3],
    sized: bool,
    encrypted: bool,
    error: Option<CString>,
}

struct Raw {
    name: String,
    target: Option<String>,
    parent: usize,
    kind: u8,
    size: u64,
    mtime: Option<i64>,
}

impl Listing {
    pub fn open(path: &Path, sizes: bool) -> Listing {
        match read(path, sizes) {
            Ok(Some((raws, sized))) => Listing::build(raws, sized),
            Ok(None) => Listing { encrypted: true, ..Listing::build(Vec::new(), false) },
            Err(e) => Listing { error: CString::new(e).ok(), ..Listing::build(Vec::new(), false) },
        }
    }

    fn build(raws: Vec<Raw>, sized: bool) -> Listing {
        let n = raws.len() + 1;
        let mut l = Listing { sized, ..Default::default() };
        let mut children = vec![Vec::new(); n];
        let (mut size, mut files) = (vec![0u64; n], vec![0u64; n]);
        for (i, r) in raws.iter().enumerate() {
            children[r.parent].push(i as u32 + 1);
            size[i + 1] = r.size;
            files[i + 1] = (r.kind == FILE) as u64;
            if let Some(t) = l.totals.get_mut(match r.kind { FILE => 0, DIR => 1, LINK => 2, _ => 3 }) {
                *t += 1;
            }
        }
        // a parent comes before its children
        for (i, r) in raws.iter().enumerate().rev() {
            size[r.parent] += size[i + 1];
            files[r.parent] += files[i + 1];
        }
        let name = |i: u32| raws[i as usize - 1].name.as_str();
        let dir = |i: u32| raws[i as usize - 1].kind == DIR;
        for c in &mut children {
            c.sort_by(|&a, &b| dir(b).cmp(&dir(a)).then_with(|| natural(name(a), name(b))));
        }
        let mut cstr = |s: &str| {
            let c = CString::new(s.replace('\0', "")).unwrap_or_default();
            let p = c.as_ptr();
            l.strings.push(c); // the heap buffer stays where it is
            p
        };
        let mut entries = Vec::with_capacity(n);
        entries.push(AqrQlEntry { name: cstr(""), target: std::ptr::null(), size: size[0], files: files[0], mtime: 0, has_mtime: false, kind: DIR });
        for (i, r) in raws.iter().enumerate() {
            entries.push(AqrQlEntry {
                name: cstr(&r.name),
                target: r.target.as_deref().map_or(std::ptr::null(), &mut cstr),
                size: size[i + 1],
                files: files[i + 1],
                mtime: r.mtime.unwrap_or(0),
                has_mtime: r.mtime.is_some(),
                kind: r.kind,
            });
        }
        l.entries = entries;
        for c in children {
            l.spans.push((l.kids.len() as u32, c.len() as u32));
            l.kids.extend(c);
        }
        l
    }

    pub fn entry(&self, i: u32) -> Option<&AqrQlEntry> {
        self.entries.get(i as usize)
    }

    pub fn children(&self, i: u32) -> &[u32] {
        self.spans.get(i as usize).map_or(&[], |&(s, n)| &self.kids[s as usize..(s + n) as usize])
    }
}

/// The entries of `path`, `None` of an encrypted archive (whose tree takes its passphrase).
fn read(path: &Path, sizes: bool) -> Result<Option<(Vec<Raw>, bool)>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    // SAFETY: the archive is not to change while it is read; where it does, its checksums tell
    let c = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| e.to_string())?;
    if aqr_archive::envelope::is_encrypted(&c) {
        return Ok(None);
    }
    let bytes = aqr_archive::locate(&c).map_or(&c[..], |r| &c[r]);
    let archive = aqr_archive::open_indexed(Payload::Plain(bytes), &NoModules, 1).map_err(|e| e.to_string())?;
    let Some(t) = archive.tree() else {
        let raw = Raw { name: "<Unnamed>".into(), target: None, parent: 0, kind: FILE, size: 0, mtime: None };
        return Ok(Some((vec![raw], false)));
    };
    let sized = match sizes {
        true => Some(archive.sized(&vec![true; archive.contents_len()]).map_err(|e| e.to_string())?),
        false => None,
    };
    let text = |b| String::from_utf8_lossy(name_bytes(b).0).into_owned();
    let raws = t.entries.iter().map(|e| {
        let (mut target, mut size) = (None, 0);
        let kind = match &e.node {
            EntryNode::Dir => DIR,
            &EntryNode::File(c) => {
                if let Some(Some((s, _))) = sized.as_ref().and_then(|s| s.get(c)) {
                    size = *s;
                }
                FILE
            }
            EntryNode::Link(to) => {
                target = Some(text(to));
                LINK
            }
            _ => OTHER,
        };
        let mtime = e.extra.mtime.filter(|m| m.is_instant()).map(|m| m.secs);
        Raw { name: text(&e.name), target, parent: e.parent.map_or(0, |p| p + 1), kind, size, mtime }
    });
    Ok(Some((raws.collect(), sizes)))
}

/// Finder's order, roughly: case aside, and a run of digits as its number.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a, b);
    while let (Some(c), Some(d)) = (x.chars().next(), y.chars().next()) {
        let o = if c.is_ascii_digit() && d.is_ascii_digit() {
            let m = x.find(|c: char| !c.is_ascii_digit()).unwrap_or(x.len());
            let n = y.find(|c: char| !c.is_ascii_digit()).unwrap_or(y.len());
            let (p, q) = (x[..m].trim_start_matches('0'), y[..n].trim_start_matches('0'));
            (x, y) = (&x[m..], &y[n..]);
            p.len().cmp(&q.len()).then(p.cmp(q))
        } else {
            (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]);
            c.to_lowercase().cmp(d.to_lowercase())
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    x.len().cmp(&y.len()).then(a.cmp(b))
}

/// The listing of `path` (a C string), sizes where `sizes`; never null, to be closed by
/// [`aqr_ql_close`].
///
/// # Safety
/// `path` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_open(path: *const c_char, sizes: bool) -> *mut Listing {
    let l = match unsafe { CStr::from_ptr(path) }.to_str() {
        Ok(p) => Listing::open(Path::new(p), sizes),
        Err(_) => Listing { error: CString::new("a path not of UTF-8").ok(), ..Listing::build(Vec::new(), false) },
    };
    Box::into_raw(Box::new(l))
}

/// # Safety
/// `l` is of [`aqr_ql_open`], closed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_close(l: *mut Listing) {
    if !l.is_null() {
        drop(unsafe { Box::from_raw(l) });
    }
}

/// What went wrong, or null.
///
/// # Safety
/// `l` is of [`aqr_ql_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_error(l: *const Listing) -> *const c_char {
    unsafe { &*l }.error.as_ref().map_or(std::ptr::null(), |e| e.as_ptr())
}

/// # Safety
/// `l` is of [`aqr_ql_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_encrypted(l: *const Listing) -> bool {
    unsafe { &*l }.encrypted
}

/// Whether the sizes were read.
///
/// # Safety
/// `l` is of [`aqr_ql_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_sized(l: *const Listing) -> bool {
    unsafe { &*l }.sized
}

/// The files, directories and links, root aside, into `out[0..3]`.
///
/// # Safety
/// `l` is of [`aqr_ql_open`], `out` of 3.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_totals(l: *const Listing, out: *mut u64) {
    unsafe { std::ptr::copy_nonoverlapping(&(*l).totals[0], out, 3) }
}

/// Entry `i`, or null past the end.
///
/// # Safety
/// `l` is of [`aqr_ql_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_entry(l: *const Listing, i: u32) -> *const AqrQlEntry {
    unsafe { &*l }.entry(i).map_or(std::ptr::null(), |e| e)
}

/// The children of entry `i`, sorted, their count into `n`.
///
/// # Safety
/// `l` is of [`aqr_ql_open`], `n` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_children(l: *const Listing, i: u32, n: *mut usize) -> *const u32 {
    let c = unsafe { &*l }.children(i);
    unsafe { *n = c.len() };
    c.as_ptr()
}

/// Chooses the language of the texts below: the first of `preferred` (BCP 47 tags, a line each,
/// the most wanted first) that the catalogs have, else English ([`aqr_l10n::init`]).
///
/// # Safety
/// `preferred` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_init(preferred: *const c_char) {
    let p = unsafe { CStr::from_ptr(preferred) }.to_string_lossy();
    aqr_l10n::init(&p.lines().collect::<Vec<_>>());
}

fn text(s: impl Into<Vec<u8>>) -> *mut c_char {
    CString::new(s).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// The line over the list: what the archive holds, its bytes (`archive`) and the files' where
/// they were read; or why there is no list.
///
/// # Safety
/// `l` is of [`aqr_ql_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_summary(l: *const Listing, archive: u64) -> *mut c_char {
    use aqr_l10n::quicklook as q;
    let l = unsafe { &*l };
    if l.encrypted {
        return text(q::ENCRYPTED.text());
    }
    if let Some(e) = &l.error {
        return text(q::could_not_list(e.to_string_lossy()));
    }
    let [files, dirs, links] = l.totals;
    let mut s = format!("{} · {}", q::files(files), q::folders(dirs));
    if links > 0 {
        s += &format!(" · {}", q::links(links));
    }
    let size = l.entries[0].size;
    let bytes = aqr_l10n::size(archive as f64);
    s += " — ";
    s += &match l.sized {
        true => q::sizes(aqr_l10n::size(size as f64), &bytes, aqr_l10n::percent(archive as f64 / size.max(1) as f64)),
        false => q::no_sizes(&bytes),
    };
    text(s)
}

/// The title of column `i`: the name, the items (of a folder), the size, the date modified.
#[unsafe(no_mangle)]
pub extern "C" fn aqr_ql_column(i: u8) -> *mut c_char {
    use aqr_l10n::quicklook as q;
    text([q::NAME, q::ITEMS, q::SIZE, q::MODIFIED].get(i as usize).map_or("", |m| m.text()))
}

/// `n` files under a folder.
#[unsafe(no_mangle)]
pub extern "C" fn aqr_ql_items(n: u64) -> *mut c_char {
    text(aqr_l10n::quicklook::items_n(n))
}

/// `bytes`, of the decimal units `aqr` tells sizes in.
#[unsafe(no_mangle)]
pub extern "C" fn aqr_ql_size(bytes: u64) -> *mut c_char {
    text(aqr_l10n::size(bytes as f64))
}

/// Frees a text of the functions above.
///
/// # Safety
/// `s` is of one of them, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aqr_ql_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = ["b", "a10", "A2", "a1", "a02x"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["a1", "A2", "a02x", "a10", "b"]);
    }
}

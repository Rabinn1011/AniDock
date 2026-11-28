//! Jump lists (3.9): the app's own entries in its right-click menu — tasks like Firefox's "New
//! private window" or VS Code's "New Window", and its lists like "Recent Folders" / "Frequent".
//! Read when the menu opens; nothing is kept afterwards.
//!
//! Where Windows keeps them (found in the 3.9 spike; the format isn't documented, so every
//! step below checks itself and gives up quietly — the menu then just has no jump list):
//!
//!  - Each app has a file `%APPDATA%\Microsoft\Windows\Recent\CustomDestinations\
//!    <hash>.customDestinations-ms`, named after a CRC-64 of its AppUserModelID (`file_hash`).
//!  - The file is a list of *categories*: tasks, named lists ("Recent Folders"), or a marker
//!    "Windows' own Recent / Frequent list goes here". Each entry in a category is a standard
//!    Windows object (a shortcut, or a shell item) saved with `IPersistStream`. We don't parse
//!    those ourselves: we hand the bytes to Windows' own object, which reads exactly its part
//!    and tells us where it stopped. Only those two object kinds are accepted — any other
//!    class ID in the file ends the reading.
//!  - The Recent / Frequent lists themselves come from a documented API
//!    (`IApplicationDocumentLists`). An app with no file at all gets Recent, Windows' default.
//!
//! Not done (user, 3.9): items you *pinned* in a jump list — stored in another undocumented
//! format, and pinning new ones would mean writing it. Apps with no AppUserModelID (the dock
//! keys them by exe path) have an implicit ID Windows derives itself; those get no jump list.

use std::path::PathBuf;

use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_IsDestListSeparator, PKEY_Title};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToBoolean, PropVariantToStringAlloc,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistStream, STREAM_SEEK_CUR,
};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    ADLT_FREQUENT, ADLT_RECENT, APPDOCLISTTYPE, ApplicationDocumentLists, FOLDERID_Recent,
    IApplicationDocumentLists, IShellItem, IShellItemImageFactory, IShellLinkW, KF_FLAG_DEFAULT,
    SHCreateItemFromIDList, SHCreateMemStream, SHGetKnownFolderPath, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_NORMALDISPLAY, ShellLink,
};
use windows::core::{GUID, HSTRING, Interface};

use crate::apps::icons::Pixels;

/// Most entries per list (Windows' default for jump lists is 10 too).
const MAX_PER_LIST: usize = 10;
/// Tasks aren't capped by Windows; this is only a sanity limit.
const MAX_TASKS: usize = 32;

/// The shell item class (saved recent files / folders are these).
const SHELL_ITEM: GUID = GUID::from_u128(0x9ac9fbe1_e0a2_4ad6_b4ee_e212013ea917);

/// Category kinds in the file, and the "known" lists.
const CUSTOM: u32 = 0;
const KNOWN: u32 = 1;
const TASKS: u32 = 2;
const KNOWN_FREQUENT: u32 = 1;
const KNOWN_RECENT: u32 = 2;
/// Every category ends with this.
const FOOTER: u32 = 0xBABF_FBAB;

pub struct JumpList {
    /// In menu order: the app's lists first, Tasks last (as on the Windows taskbar).
    pub sections: Vec<Section>,
}

pub struct Section {
    pub name: String,
    pub entries: Vec<Entry>,
}

pub struct Entry {
    pub title: String,
    /// Small icon for the menu, if one could be found.
    pub icon: Option<Pixels>,
    /// What opening it runs: a file / program / shell location, plus arguments and folder.
    pub target: String,
    pub args: String,
    pub dir: String,
}

impl JumpList {
    /// Every entry, in menu order (menu item i ↔ entry i).
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.sections.iter().flat_map(|s| s.entries.iter())
    }
}

/// The jump list of the app with this AppUserModelID; icons `icon_px` square. Empty when there
/// is none, or when the files don't look like we expect.
pub fn load(app_id: &str, icon_px: i32) -> JumpList {
    let mut sections = Vec::new();
    let mut tasks = None;
    let custom = folder("CustomDestinations")
        .map(|d| d.join(format!("{}.customDestinations-ms", file_hash(app_id))))
        .and_then(|path| std::fs::read(path).ok());
    match custom.as_deref().map(|bytes| parse(bytes, &mut ComLoader)) {
        Some(Some(categories)) if !categories.is_empty() => {
            for category in categories {
                match category {
                    Category::Custom(name, objects) => {
                        let entries = entries(objects, icon_px, MAX_PER_LIST);
                        if !entries.is_empty() {
                            sections.push(Section { name, entries });
                        }
                    }
                    Category::Known(list) => {
                        if let Some(section) = known(app_id, list, icon_px) {
                            sections.push(section);
                        }
                    }
                    Category::Tasks(objects) => tasks = Some(entries(objects, icon_px, MAX_TASKS)),
                }
            }
        }
        // No list of its own (or one we can't read): Windows shows Recent by default.
        _ => sections.extend(known(app_id, KNOWN_RECENT, icon_px)),
    }
    if let Some(entries) = tasks.filter(|t| !t.is_empty()) {
        sections.push(Section {
            name: "Tasks".into(),
            entries,
        });
    }
    JumpList { sections }
}

/// `<Recent folder>\<name>` — usually `%APPDATA%\Microsoft\Windows\Recent`, but asked of
/// Windows rather than built from %APPDATA%: that variable can point elsewhere (our own
/// tests point it at a copy of the config — 5.6: Firefox's jump list then came up empty).
fn folder(name: &str) -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Recent, KF_FLAG_DEFAULT, None).ok()?;
        let recent = path.to_string();
        CoTaskMemFree(Some(path.0 as *const _)); // Windows allocated it; we free it
        Some(PathBuf::from(recent.ok()?).join(name))
    }
}

/// The jump-list file name for an AppUserModelID: CRC-64 (reflected, polynomial
/// 0x92C64265D32139A4, start all ones) of the ID in upper case, as UTF-16. Found in the 3.9
/// spike by matching Explorer's well-known file name; checked against all pinned apps.
fn file_hash(app_id: &str) -> String {
    let mut crc = u64::MAX;
    for unit in app_id.to_uppercase().encode_utf16() {
        for byte in unit.to_le_bytes() {
            crc ^= byte as u64;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0x92C6_4265_D321_39A4
                } else {
                    crc >> 1
                };
            }
        }
    }
    format!("{crc:016x}")
}

/// One category of the file, with its objects still unread (`T`: see `Loader`).
#[derive(Debug, PartialEq)]
enum Category<T> {
    Custom(String, Vec<T>),
    Known(u32),
    Tasks(Vec<T>),
}

/// Turns one saved object into a value: given its class ID and the bytes from where it
/// starts (to the end of the file), returns the object and how many bytes it used. A trait so
/// the tests can parse files without COM.
trait Loader {
    type Object;
    fn load(&mut self, class: GUID, bytes: &[u8]) -> Option<(Self::Object, usize)>;
}

/// The file's layout: version (2), category count, a reserved field, then the categories.
/// `None` if anything doesn't fit.
fn parse<L: Loader>(bytes: &[u8], loader: &mut L) -> Option<Vec<Category<L::Object>>> {
    let mut r = Reader { bytes, at: 0 };
    if r.u32()? != 2 {
        return None;
    }
    let count = r.u32()?;
    r.u32()?;
    let mut categories = Vec::new();
    for _ in 0..count.min(64) {
        let category = match r.u32()? {
            CUSTOM => {
                let len = r.u16()? as usize;
                let name = String::from_utf16_lossy(&r.u16s(len)?);
                Category::Custom(name, objects(&mut r, loader)?)
            }
            KNOWN => Category::Known(r.u32()?),
            TASKS => Category::Tasks(objects(&mut r, loader)?),
            _ => return None,
        };
        if r.u32()? != FOOTER {
            return None;
        }
        categories.push(category);
    }
    Some(categories)
}

/// A count, then that many saved objects (class ID + the object's own bytes).
fn objects<L: Loader>(r: &mut Reader, loader: &mut L) -> Option<Vec<L::Object>> {
    let count = r.u32()?;
    let mut list = Vec::new();
    for _ in 0..count.min(1000) {
        let class = GUID::from_values(r.u32()?, r.u16()?, r.u16()?, r.take(8)?.try_into().ok()?);
        let (object, used) = loader.load(class, &r.bytes[r.at..])?;
        r.take(used)?;
        list.push(object);
    }
    Some(list)
}

/// Little-endian reading with bounds checks: any read past the end is `None`.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let slice = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(slice)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u16s(&mut self, n: usize) -> Option<Vec<u16>> {
        let raw = self.take(n.checked_mul(2)?)?;
        Some(
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect(),
        )
    }
}

/// The real loader: Windows' own shortcut / shell item objects read their bytes.
struct ComLoader;

enum Object {
    Link(IShellLinkW),
    Item(IShellItem),
}

impl Loader for ComLoader {
    type Object = Object;
    fn load(&mut self, class: GUID, bytes: &[u8]) -> Option<(Object, usize)> {
        // Only these two: the file names the class to create, and we don't create anything
        // else from a file's say-so.
        if class != ShellLink && class != SHELL_ITEM {
            return None;
        }
        unsafe {
            let stream = SHCreateMemStream(Some(bytes))?;
            let object: IPersistStream =
                CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER).ok()?;
            object.Load(&stream).ok()?;
            let mut used = 0u64;
            stream.Seek(0, STREAM_SEEK_CUR, Some(&mut used)).ok()?;
            let object = if class == ShellLink {
                Object::Link(object.cast().ok()?)
            } else {
                Object::Item(object.cast().ok()?)
            };
            Some((object, used as usize))
        }
    }
}

/// Menu entries for loaded objects (separators and unusable ones left out).
fn entries(objects: Vec<Object>, icon_px: i32, most: usize) -> Vec<Entry> {
    objects
        .into_iter()
        .filter_map(|o| match o {
            Object::Link(link) => link_entry(&link, icon_px),
            Object::Item(item) => item_entry(&item, icon_px),
        })
        .take(most)
        .collect()
}

/// One of Windows' own lists (Recent / Frequent) for the app, if it has anything in it.
fn known(app_id: &str, list: u32, icon_px: i32) -> Option<Section> {
    let (kind, name): (APPDOCLISTTYPE, &str) = match list {
        KNOWN_FREQUENT => (ADLT_FREQUENT, "Frequent"),
        KNOWN_RECENT => (ADLT_RECENT, "Recent"),
        _ => return None,
    };
    unsafe {
        let lists: IApplicationDocumentLists =
            CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER).ok()?;
        lists.SetAppID(&HSTRING::from(app_id)).ok()?;
        let array: IObjectArray = lists.GetList(kind, MAX_PER_LIST as u32).ok()?;
        let count = array.GetCount().ok()?;
        let entries: Vec<Entry> = (0..count)
            .filter_map(|i| array.GetAt::<IShellItem>(i).ok())
            .filter_map(|item| item_entry(&item, icon_px))
            .take(MAX_PER_LIST)
            .collect();
        (!entries.is_empty()).then(|| Section {
            name: name.into(),
            entries,
        })
    }
}

fn link_entry(link: &IShellLinkW, icon_px: i32) -> Option<Entry> {
    unsafe {
        let store: Option<IPropertyStore> = link.cast().ok();
        if store.as_ref().is_some_and(is_separator) {
            return None;
        }
        let mut buf = [0u16; 1024];
        let _ = link.GetPath(&mut buf, std::ptr::null_mut(), 0);
        let mut target = wide(&buf);
        let mut args = [0u16; 2048];
        let _ = link.GetArguments(&mut args);
        let mut dir = [0u16; 1024];
        let _ = link.GetWorkingDirectory(&mut dir);
        // No file path (e.g. a Store app's task): its shell location ("shell:..." or a
        // "::{...}" path), which the shell opens just the same.
        let item: Option<IShellItem> = link
            .GetIDList()
            .ok()
            .filter(|pidl| !pidl.is_null())
            .and_then(|pidl| {
                let item = SHCreateItemFromIDList(pidl).ok();
                CoTaskMemFree(Some(pidl as *const _));
                item
            });
        if target.is_empty() {
            target = item.as_ref().and_then(|i| name(i, true))?;
        }
        let title = store
            .as_ref()
            .and_then(|s| string_property(s, &PKEY_Title))
            .or_else(|| item.as_ref().and_then(|i| name(i, false)))
            .unwrap_or_else(|| target.rsplit('\\').next().unwrap_or(&target).to_owned());
        let icon =
            link_icon(link, icon_px).or_else(|| item.as_ref().and_then(|i| item_icon(i, icon_px)));
        Some(Entry {
            title,
            icon,
            target,
            args: wide(&args),
            dir: wide(&dir),
        })
    }
}

fn item_entry(item: &IShellItem, icon_px: i32) -> Option<Entry> {
    Some(Entry {
        title: name(item, false)?,
        icon: item_icon(item, icon_px),
        target: name(item, true)?,
        args: String::new(),
        dir: String::new(),
    })
}

/// The icon a shortcut asks for (e.g. Firefox's private-window mask), if it names one.
fn link_icon(link: &IShellLinkW, icon_px: i32) -> Option<Pixels> {
    let mut path = [0u16; 1024];
    let mut index = 0;
    unsafe { link.GetIconLocation(&mut path, &mut index).ok()? };
    let path = wide(&path);
    (!path.is_empty())
        .then(|| crate::apps::icons::from_icon_file(&path, index, icon_px))
        .flatten()
}

fn item_icon(item: &IShellItem, icon_px: i32) -> Option<Pixels> {
    let factory: IShellItemImageFactory = item.cast().ok()?;
    crate::apps::icons::shell_image(&factory, icon_px)
}

/// An item's display name, or (`parsing`) the path / shell location that opens it.
fn name(item: &IShellItem, parsing: bool) -> Option<String> {
    let kind = if parsing {
        SIGDN_DESKTOPABSOLUTEPARSING
    } else {
        SIGDN_NORMALDISPLAY
    };
    unsafe {
        let p = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty())
    }
}

fn is_separator(store: &IPropertyStore) -> bool {
    unsafe {
        let Ok(mut value) = store.GetValue(&PKEY_AppUserModel_IsDestListSeparator) else {
            return false;
        };
        let yes = PropVariantToBoolean(&value).is_ok_and(|b| b.as_bool());
        let _ = PropVariantClear(&mut value);
        yes
    }
}

fn string_property(
    store: &IPropertyStore,
    key: &windows::Win32::Foundation::PROPERTYKEY,
) -> Option<String> {
    unsafe {
        let mut value = store.GetValue(key).ok()?;
        let text = PropVariantToStringAlloc(&value).ok();
        let _ = PropVariantClear(&mut value);
        let text = text?;
        let s = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        s.filter(|s| !s.is_empty())
    }
}

/// A zero-terminated UTF-16 buffer as a String.
fn wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_match_windows() {
        // Seen on the user's PC (3.9 spike).
        assert_eq!(file_hash("Microsoft.Windows.Explorer"), "f01b4d95cf55d32a");
        assert_eq!(file_hash("308046B0AF4A39CB"), "6824f4a902c78fbd"); // Firefox
        assert_eq!(file_hash("Microsoft.VisualStudioCode"), "1ced32d74a95c7bc");
        // Case doesn't matter (Windows upper-cases the ID first).
        assert_eq!(file_hash("microsoft.windows.explorer"), "f01b4d95cf55d32a");
    }

    /// Fake objects: a byte giving their length (incl. itself), then filler.
    struct Fake;
    impl Loader for Fake {
        type Object = u8;
        fn load(&mut self, class: GUID, bytes: &[u8]) -> Option<(u8, usize)> {
            if class != ShellLink {
                return None;
            }
            let len = *bytes.first()?;
            (len as usize <= bytes.len()).then_some((len, len as usize))
        }
    }

    fn object(len: u8) -> Vec<u8> {
        let mut v = ShellLink.to_u128().to_be_bytes().to_vec();
        // GUIDs are stored as (u32, u16, u16) little-endian + 8 bytes.
        v[0..4].reverse();
        v[4..6].reverse();
        v[6..8].reverse();
        v.push(len);
        v.extend(std::iter::repeat_n(0xEE, len as usize - 1));
        v
    }

    fn file() -> Vec<u8> {
        let mut f = Vec::new();
        let u32s = |f: &mut Vec<u8>, v: &[u32]| v.iter().for_each(|x| f.extend(x.to_le_bytes()));
        u32s(&mut f, &[2, 3, 0]);
        // Tasks with two objects.
        u32s(&mut f, &[TASKS, 2]);
        f.extend(object(5));
        f.extend(object(9));
        u32s(&mut f, &[FOOTER]);
        // A custom category "Hi" with one object.
        u32s(&mut f, &[CUSTOM]);
        f.extend(2u16.to_le_bytes());
        f.extend("Hi".encode_utf16().flat_map(|c| c.to_le_bytes()));
        u32s(&mut f, &[1]);
        f.extend(object(3));
        u32s(&mut f, &[FOOTER]);
        // Recent goes here.
        u32s(&mut f, &[KNOWN, KNOWN_RECENT, FOOTER]);
        f
    }

    #[test]
    fn parses_categories_in_order() {
        let parsed = parse(&file(), &mut Fake).unwrap();
        assert_eq!(
            parsed,
            vec![
                Category::Tasks(vec![5, 9]),
                Category::Custom("Hi".into(), vec![3]),
                Category::Known(KNOWN_RECENT),
            ]
        );
    }

    #[test]
    fn anything_unexpected_reads_as_nothing() {
        let good = file();
        // Cut short anywhere: never a panic, never garbage.
        for len in 0..good.len() {
            assert!(parse(&good[..len], &mut Fake).is_none(), "cut at {len}");
        }
        // Wrong version.
        let mut bad = good.clone();
        bad[0] = 3;
        assert!(parse(&bad, &mut Fake).is_none());
        // An object of a class we don't accept.
        let mut bad = good.clone();
        bad[20] ^= 0xFF; // inside the first object's class ID
        assert!(parse(&bad, &mut Fake).is_none());
    }
}

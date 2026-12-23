//! Windows icon resource (`.res`) written without a resource compiler (brand slice 1, BRAND.md §1).
//!
//! The MSVC linker takes a compiled resource file as an input and links it into the executable, so the program icon
//! (Explorer, desktop / start-menu shortcuts, Alt+Tab, the taskbar via `LoadImageW(…, 1, IMAGE_ICON, …)`) comes from
//! the brand `.ico` without `rc.exe` and without a C/C++ tool in the build. Layout = Microsoft's documented `.res`
//! format: a 32-byte empty entry, then one `RT_ICON` entry per image of the `.ico` (ids 1..n) and one `RT_GROUP_ICON`
//! entry (id 1) whose directory points at those ids. Shared by `build.rs` and the unit tests of the binary.

/// One image of an `.ico` file: its 16-byte directory entry fields + the image bytes (BMP DIB or PNG).
pub struct IcoImage {
    pub width: u8,
    pub height: u8,
    pub colors: u8,
    pub planes: u16,
    pub bit_count: u16,
    pub data: Vec<u8>,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Parse an `.ico` file (ICONDIR + ICONDIRENTRY[] + images).
pub fn parse_ico(b: &[u8]) -> Result<Vec<IcoImage>, String> {
    if u16_at(b, 0) != Some(0) || u16_at(b, 2) != Some(1) {
        return Err("not an .ico file (ICONDIR reserved 0 / type 1)".into());
    }
    let n = u16_at(b, 4).ok_or("truncated ICONDIR")? as usize;
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let e = 6 + 16 * k;
        let head = b.get(e..e + 16).ok_or("truncated ICONDIRENTRY")?;
        let size = u32_at(head, 8).ok_or("entry")? as usize;
        let off = u32_at(head, 12).ok_or("entry")? as usize;
        let data = b
            .get(off..off + size)
            .ok_or_else(|| format!("image {k} lies outside the file"))?
            .to_vec();
        out.push(IcoImage {
            width: head[0],
            height: head[1],
            colors: head[2],
            planes: u16_at(head, 4).ok_or("entry")?,
            bit_count: u16_at(head, 6).ok_or("entry")?,
            data,
        });
    }
    if out.is_empty() {
        return Err(".ico file without images".into());
    }
    Ok(out)
}

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// LANG_NEUTRAL / SUBLANG_NEUTRAL – what `rc` writes for a resource script without a LANGUAGE statement is
/// en-US (0x0409); the loader falls back to any language, the id is what matters. 0x0409 keeps the file equal to
/// a resource compiler's output for `1 ICON "x.ico"`.
const LANG: u16 = 0x0409;
/// MOVEABLE | PURE (| DISCARDABLE for the images) – the flags resource compilers write for icons.
const FLAGS_ICON: u16 = 0x1010;
const FLAGS_GROUP: u16 = 0x1030;

fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

fn entry(out: &mut Vec<u8>, typ: u16, id: u16, flags: u16, data: &[u8]) {
    let mut h = Vec::with_capacity(32);
    h.extend_from_slice(&(data.len() as u32).to_le_bytes());
    h.extend_from_slice(&32u32.to_le_bytes()); // header size: 8 + type 4 + name 4 + 16
    h.extend_from_slice(&0xFFFFu16.to_le_bytes());
    h.extend_from_slice(&typ.to_le_bytes());
    h.extend_from_slice(&0xFFFFu16.to_le_bytes());
    h.extend_from_slice(&id.to_le_bytes());
    h.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    h.extend_from_slice(&flags.to_le_bytes());
    h.extend_from_slice(&LANG.to_le_bytes());
    h.extend_from_slice(&0u32.to_le_bytes()); // Version
    h.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(&h);
    out.extend_from_slice(data);
    pad4(out);
}

/// The `.res` bytes for icon group id 1 made of the images of `ico`.
pub fn icon_res(ico: &[u8]) -> Result<Vec<u8>, String> {
    let imgs = parse_ico(ico)?;
    let mut out = Vec::new();
    // the empty first entry every 32-bit resource file starts with
    out.extend_from_slice(&[
        0, 0, 0, 0, 0x20, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0,
    ]);
    let mut group = Vec::with_capacity(6 + 14 * imgs.len());
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(imgs.len() as u16).to_le_bytes());
    for (k, im) in imgs.iter().enumerate() {
        let id = (k + 1) as u16;
        entry(&mut out, RT_ICON, id, FLAGS_ICON, &im.data);
        group.extend_from_slice(&[im.width, im.height, im.colors, 0]);
        // an .ico entry may leave planes 0; resource compilers write 1 (what the image itself says)
        group.extend_from_slice(&im.planes.max(1).to_le_bytes());
        group.extend_from_slice(&im.bit_count.to_le_bytes());
        group.extend_from_slice(&(im.data.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut out, RT_GROUP_ICON, 1, FLAGS_GROUP, &group);
    Ok(out)
}

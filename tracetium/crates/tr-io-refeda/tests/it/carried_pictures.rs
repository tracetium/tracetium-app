//! Pictures and fonts that objects bring from another file: the image stream (`/Storage`) of a sheet and of a library,
//! and the font table of a library. The streams are taken apart here by hand, not with the crate's readers.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tr_io_refeda::schdoc::{read_schdoc_bytes, write_schdoc};
use tr_io_refeda::schlib::{self, LibEdit, LibExtras};
use tr_model::sch::{SchFont, SchId, SchKind, SchObject, Sheet};

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-carried-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn stream(file: &[u8], name: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let mut d = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut d).unwrap();
    d
}

/// Header text and (name, picture bytes) of every record.
fn storage(file: &[u8]) -> (String, Vec<(String, Vec<u8>)>) {
    let st = stream(file, "/Storage");
    let long = |at: usize| u32::from_le_bytes(st[at..at + 4].try_into().unwrap());
    let mut at = 4 + long(0) as usize;
    let head = String::from_utf8(st[4..at - 1].to_vec()).unwrap();
    assert_eq!(st[at - 1], 0);
    let mut list = Vec::new();
    while at < st.len() {
        assert_eq!((long(at) >> 24, st[at + 4]), (1, 0xD0));
        let end = at + 4 + (long(at) & 0xFF_FFFF) as usize;
        let name_end = at + 6 + usize::from(st[at + 5]);
        assert_eq!(name_end + 4 + long(name_end) as usize, end);
        let z = &st[name_end + 4..end];
        list.push((
            String::from_utf8(st[at + 6..name_end].to_vec()).unwrap(),
            miniz_oxide::inflate::decompress_to_vec_zlib(z).unwrap(),
        ));
        at = end;
    }
    (head, list)
}

/// A picture as an object carries it.
fn picture(bytes: &[u8]) -> Arc<[u8]> {
    let z = miniz_oxide::deflate::compress_to_vec_zlib(bytes, 6);
    let mut d = (z.len() as u32).to_le_bytes().to_vec();
    d.extend(z);
    d.into()
}

fn image(name: &str, bytes: &[u8]) -> SchObject {
    let mut p = tr_model::sch::Props::default();
    for (k, v) in [("RECORD", "30"), ("EmbedImage", "T"), ("FileName", name)] {
        p.set(k, v);
    }
    let mut o = tr_io_refeda::schdoc::object_from_props(0, p);
    o.picture = Some(picture(bytes));
    o
}

fn add(sheet: &mut Sheet, mut o: SchObject) {
    o.id = SchId(sheet.objects.len() as u32);
    sheet.objects.push(o);
}

fn save(sheet: &Sheet, template: &[u8], to: &Path) -> Vec<u8> {
    write_schdoc(sheet, Some(template), to).unwrap();
    std::fs::read(to).unwrap()
}

fn sample(d: &Path, name: &str) -> (Vec<u8>, Sheet) {
    tr_io_refeda::sample::write_sample_project(d).unwrap();
    let bytes = std::fs::read(d.join(name)).unwrap();
    let sheet = read_schdoc_bytes(name, &bytes).unwrap();
    (bytes, sheet)
}

#[test]
fn a_sheet_takes_the_pictures_its_images_carry() {
    let d = folder("sheet");
    let (top_bytes, top) = sample(&d, "Top.SchDoc");
    let (_, logo) = storage(&top_bytes);
    let (bytes, mut sheet) = sample(&d, "Child.SchDoc");
    let file = cfb::CompoundFile::open(std::io::Cursor::new(&bytes)).unwrap();
    assert!(!file.exists("/Storage"));

    // an image from the other sheet
    let from = top.of_kind(SchKind::Image).next().unwrap();
    add(&mut sheet, from.clone());
    let to = d.join("out.SchDoc");
    let one = save(&sheet, &bytes, &to);
    let (head, list) = storage(&one);
    assert_eq!(head, "|HEADER=Icon storage|Weight=1");
    assert_eq!(list, logo);

    // nothing new: the stream stays byte for byte, also after a second read
    let again = read_schdoc_bytes("a", &one).unwrap();
    assert_eq!(
        again.of_kind(SchKind::Image).next().unwrap().picture,
        from.picture
    );
    assert_eq!(
        stream(&save(&again, &one, &to), "/Storage"),
        stream(&one, "/Storage")
    );

    // two more images with one picture: one record more, the first one as it was
    let mut more = again.clone();
    add(&mut more, image("C:\\b.bmp", b"BM-b"));
    add(&mut more, image("c:\\B.bmp", b"BM-b"));
    let two = save(&more, &one, &to);
    let (head, list) = storage(&two);
    assert_eq!(head, "|HEADER=Icon storage|Weight=2");
    assert_eq!(list[0], logo[0]);
    assert_eq!(list[1], ("C:\\b.bmp".to_string(), b"BM-b".to_vec()));
    let first = stream(&one, "/Storage");
    let head = 4 + "|HEADER=Icon storage|Weight=1\0".len();
    assert_eq!(stream(&two, "/Storage")[head..first.len()], first[head..]);
}

#[test]
fn a_name_belongs_to_one_picture() {
    let d = folder("name");
    let (bytes, mut sheet) = sample(&d, "Top.SchDoc");
    let to = d.join("out.SchDoc");
    let logo = sheet.objects.iter().position(|o| o.kind == SchKind::Image);
    let logo = logo.unwrap();
    let name = sheet.objects[logo].props.get("FileName").unwrap();
    let other = image(&name.to_uppercase(), b"BM-other");
    add(&mut sheet, other);

    // two images of the sheet: which one is meant is not ours to say, the file stays as it was
    std::fs::write(&to, b"before").unwrap();
    let e = write_schdoc(&sheet, Some(&bytes), &to).unwrap_err();
    assert!(
        e.to_string().contains("two different pictures are named"),
        "{e}"
    );
    assert_eq!(std::fs::read(&to).unwrap(), b"before");

    // the image that had the picture is gone: its record gives way
    sheet.objects[logo].deleted = true;
    let (head, list) = storage(&save(&sheet, &bytes, &to));
    assert_eq!(head, "|HEADER=Icon storage|Weight=1");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].1, b"BM-other");
}

#[test]
fn a_file_without_a_sound_image_stream_takes_pictures() {
    let d = folder("damaged");
    let (bytes, mut sheet) = sample(&d, "Child.SchDoc");
    add(&mut sheet, image("b.bmp", b"BM-b"));
    let to = d.join("out.SchDoc");
    let with = |st: Option<&[u8]>| {
        let p = d.join("template.SchDoc");
        std::fs::write(&p, &bytes).unwrap();
        let mut c = cfb::open_rw(&p).unwrap();
        if let Some(st) = st {
            std::io::Write::write_all(&mut c.create_stream("/Storage").unwrap(), st).unwrap();
        }
        drop(c);
        std::fs::read(&p).unwrap()
    };
    // RefEDA leaves the count out when there is no image
    let bare = b"\x15\0\0\0|HEADER=Icon storage\0";
    for st in [None, Some(&b""[..]), Some(b"\xff\xff"), Some(bare)] {
        let (head, list) = storage(&save(&sheet, &with(st), &to));
        assert_eq!(head, "|HEADER=Icon storage|Weight=1", "{st:?}");
        assert_eq!(list, [("b.bmp".to_string(), b"BM-b".to_vec())], "{st:?}");
    }
    // a record that runs past the end keeps its place behind the readable ones
    let mut st = bare.to_vec();
    st.extend(b"\xff\0\0\x01\xd0rest");
    let out = save(&sheet, &with(Some(&st)), &to);
    assert!(stream(&out, "/Storage").ends_with(b"\xff\0\0\x01\xd0rest"));
    let back = read_schdoc_bytes("a", &out).unwrap();
    assert_eq!(
        back.of_kind(SchKind::Image).next().unwrap().picture,
        Some(picture(b"BM-b"))
    );
}

fn font(name: &str, size: u16) -> SchFont {
    SchFont {
        name: name.into(),
        size,
        bold: name == "Arial",
        italic: false,
        underline: false,
        rotation: 0,
    }
}

#[test]
fn a_library_takes_fonts_and_pictures() {
    let d = folder("library");
    tr_io_refeda::sample::write_sample_project(&d).unwrap();
    let path = d.join("Sample.SchLib");
    let bytes = std::fs::read(&path).unwrap();
    let parts = schlib::read_schlib_bytes(&bytes).unwrap();
    let part = parts.iter().find(|p| p.name == "RES").unwrap();
    let own = part.objects[0].fonts.clone().unwrap();
    assert_eq!(*own, [font("Times New Roman", 10)]);

    let edit = |record, props, untouched| LibEdit {
        props,
        record,
        untouched,
    };
    let mut edits: Vec<LibEdit> = (part.objects.iter().enumerate())
        .map(|(k, o)| edit(Some(k), o.props.clone(), true))
        .collect();
    let text = edits
        .iter()
        .position(|e| e.props.get("RECORD") == Some("34"));
    let text = &mut edits[text.unwrap()];
    // the editor's table: the library's font, one nobody uses, and the new one
    let fonts = [own[0].clone(), font("Courier New", 8), font("Arial", 14)];
    text.props.set("FontID", "3");
    text.untouched = false;
    let logo = image("logo.bmp", b"BM-logo");
    edits.push(edit(None, logo.props.clone(), false));
    let extras = LibExtras {
        fonts: &fonts,
        pictures: std::slice::from_ref(&logo),
    };
    schlib::write_schlib_component_with(&bytes, part, &edits, &extras, &path).unwrap();

    let out = std::fs::read(&path).unwrap();
    assert_eq!(
        storage(&out).1,
        [("logo.bmp".to_string(), b"BM-logo".to_vec())]
    );
    let head = |file: &[u8]| {
        let h = stream(file, "/FileHeader");
        let n = u32::from_le_bytes(h[..4].try_into().unwrap()) as usize;
        String::from_utf8_lossy(&h[4..4 + n]).into_owned()
    };
    // behind the font before, every other key where it was (one record more)
    let weight = |h: &str| -> i64 {
        let v = h.split("|Weight=").nth(1).unwrap();
        v.split('|').next().unwrap().parse().unwrap()
    };
    let (before, after) = (head(&bytes), head(&out));
    let (w, one) = (
        weight(&before),
        "|FontIdCount=1|Size1=10|FontName1=Times New Roman",
    );
    let two = "|FontIdCount=2|Size1=10|FontName1=Times New Roman|Size2=14|Bold2=T|FontName2=Arial";
    let want = before
        .replace(one, two)
        .replace(&format!("|Weight={w}|"), &format!("|Weight={}|", w + 1));
    assert_eq!(after, want);

    let back = schlib::read_schlib_bytes(&out).unwrap();
    let back_part = back.iter().find(|p| p.name == "RES").unwrap();
    let shown = back_part
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Designator);
    let shown = shown.unwrap();
    assert_eq!(shown.props.get("FontID"), Some("2"));
    assert_eq!(shown.fonts.as_ref().unwrap()[1], fonts[2]);
    let images: Vec<_> = back_part
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Image)
        .collect();
    assert_eq!(images[0].picture, logo.picture);
    // the other parts are untouched
    for p in parts.iter().filter(|p| p.name != "RES") {
        let q = back.iter().find(|q| q.name == p.name).unwrap();
        assert_eq!(q.records, p.records, "{}", p.name);
    }

    // a second part with the same font finds it in the table, whatever number the editor has for it
    let other = parts
        .iter()
        .find(|p| p.name != "RES" && p.objects.iter().any(|o| o.kind == SchKind::Designator));
    let Some(other) = other else { return };
    let edits: Vec<LibEdit> = (other.objects.iter().enumerate())
        .map(|(k, o)| {
            let mut props = o.props.clone();
            let des = o.kind == SchKind::Designator;
            if des {
                props.set("FontID", "3");
            }
            edit(Some(k), props, !des)
        })
        .collect();
    schlib::write_schlib_component_with(&out, other, &edits, &extras_of(&fonts), &path).unwrap();
    let last = std::fs::read(&path).unwrap();
    assert_eq!(head(&last), after);
    let parts = schlib::read_schlib_bytes(&last).unwrap();
    let part = parts.iter().find(|p| p.name == other.name).unwrap();
    let des = part.objects.iter().find(|o| o.kind == SchKind::Designator);
    assert_eq!(des.unwrap().props.get("FontID"), Some("2"));
}

#[test]
fn a_damaged_font_count_of_a_library_is_reported() {
    let d = folder("fontcount");
    let path = d.join("a.SchLib");
    tr_io_refeda::sample::write_sample_project(&d).unwrap();
    std::fs::copy(d.join("Sample.SchLib"), &path).unwrap();
    let mut head = stream(&std::fs::read(&path).unwrap(), "/FileHeader");
    let at = head
        .windows(13)
        .position(|w| w == b"FontIdCount=1")
        .unwrap();
    head.splice(at + 12..at + 13, *b"2000000000");
    let len = (head.len() - 4) as u32;
    head[..4].copy_from_slice(&len.to_le_bytes());
    let mut c = cfb::open_rw(&path).unwrap();
    std::io::Write::write_all(&mut c.create_stream("/FileHeader").unwrap(), &head).unwrap();
    drop(c);

    let bytes = std::fs::read(&path).unwrap();
    let (parts, notes) = schlib::read_schlib_reported(&bytes).unwrap();
    assert!(notes.iter().any(|n| n.contains("font table")), "{notes:?}");
    assert!(parts[0].objects[0].fonts.as_ref().unwrap().is_empty());
    // a font the table cannot take: the file stays as it is
    let edits: Vec<LibEdit> = (parts[0].objects.iter().enumerate())
        .map(|(k, o)| LibEdit {
            props: o.props.clone(),
            record: Some(k),
            untouched: true,
        })
        .collect();
    let fonts = [font("Arial", 14)];
    let extras = extras_of(&fonts);
    schlib::write_schlib_component_with(&bytes, &parts[0], &edits, &extras, &path).unwrap_err();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

fn extras_of(fonts: &[SchFont]) -> LibExtras<'_> {
    LibExtras {
        fonts,
        pictures: &[],
    }
}

/// All symbols of a library share one image stream: a picture whose name another symbol shows a different picture
/// under gets a name of its own, the same one at every save.
#[test]
fn symbols_with_one_picture_name_keep_their_pictures() {
    let d = folder("twosymbols");
    tr_io_refeda::sample::write_sample_project(&d).unwrap();
    let path = d.join("Sample.SchLib");
    let read = || schlib::read_schlib_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let part = |name: &str| read().into_iter().find(|p| p.name == name).unwrap();
    let copy: Vec<LibEdit> = (part("RES").objects.iter())
        .map(|o| {
            let mut props = o.props.clone();
            if o.kind == SchKind::Component {
                props.set("LibReference", "RES2");
            }
            LibEdit {
                props,
                record: None,
                untouched: false,
            }
        })
        .collect();
    schlib::add_schlib_component_with_objects(Some(&path), &path, "RES2", "", &copy).unwrap();
    // a save of the symbol with `logo` added
    let save = |name: &str, logo: Option<SchObject>| {
        let part = part(name);
        let mut edits: Vec<LibEdit> = (part.objects.iter().enumerate())
            .map(|(k, o)| LibEdit {
                props: o.props.clone(),
                record: Some(k),
                untouched: true,
            })
            .collect();
        let mut pictures = part.objects.clone();
        if let Some(o) = logo {
            edits.push(LibEdit {
                props: o.props.clone(),
                record: None,
                untouched: false,
            });
            pictures.push(o);
        }
        let extras = LibExtras {
            fonts: &[],
            pictures: &pictures,
        };
        let bytes = std::fs::read(&path).unwrap();
        schlib::write_schlib_component_with(&bytes, &part, &edits, &extras, &path).unwrap();
    };
    let shown = |name: &str| -> Vec<(String, Option<Arc<[u8]>>)> {
        let images = part(name).objects.into_iter();
        let images = images.filter(|o| o.kind == SchKind::Image);
        images
            .map(|o| (o.props.get("FileName").unwrap().to_string(), o.picture))
            .collect()
    };
    let is = |name: &str, bytes: &[u8]| (name.to_string(), Some(picture(bytes)));
    save("RES", Some(image("logo.png", b"first")));
    save("RES2", Some(image("LOGO.png", b"second")));
    assert_eq!(shown("RES"), [is("logo.png", b"first")]);
    assert_eq!(shown("RES2"), [is("LOGO (2).png", b"second")]);
    // the same picture again finds its place, an unchanged symbol changes nothing, one picture is shared
    save("RES2", Some(image("logo.png", b"second")));
    save("RES2", Some(image("logo.png", b"first")));
    let file = std::fs::read(&path).unwrap();
    save("RES", None);
    assert_eq!(storage(&std::fs::read(&path).unwrap()), storage(&file));
    let two = [
        is("LOGO (2).png", b"second"),
        is("logo (2).png", b"second"),
        is("logo.png", b"first"),
    ];
    assert_eq!(shown("RES2"), two);
    assert_eq!(shown("RES"), [is("logo.png", b"first")]);
    let names: Vec<String> = storage(&file).1.into_iter().map(|r| r.0).collect();
    assert_eq!(names, ["logo.png", "LOGO (2).png"]);
}

//! Components deleted from a file that lists its pads by record number: the lists lose the entries of their pads, the
//! entries of all others name the same pads as before.
use crate::delete_pads::{entries, listed};
use crate::pad_via_mask_records::{read, streams, with_stream, Tmp};
use tr_io_refeda::pcbwrite::removal_refusal;
use tr_model::{mil, Board, BoardBuilder, Point};

fn without(b: &Board, designator: &str) -> Board {
    let part = b.components().iter().find(|c| c.designator == designator);
    let id = part.unwrap().id;
    let mut e = BoardBuilder::from_board(b.clone());
    e.remove(id);
    e.build()
}

#[test]
fn the_entries_of_its_pads_go_with_the_component() {
    let t = Tmp::new("delete_component");
    let file = listed(&t);
    let b = read(&file);
    let r1 = b.components().iter().find(|c| c.designator == "R1");
    let r1 = r1.unwrap().id;
    let own = b.pads().iter().filter(|p| p.component == Some(r1));
    let own: Vec<String> = own
        .map(|p| format!("{} {:?}", p.name, p.position))
        .collect();
    assert_eq!(own.len(), 2);
    let saved = t.save(&without(&b, "R1"), &file).unwrap();
    let mut expected = entries(&file);
    for pad in &own {
        expected.remove(pad).unwrap();
    }
    assert_eq!(entries(&saved), expected);
    let back = read(&saved);
    let names = |b: &Board| -> Vec<String> {
        let parts = b.components().iter();
        parts.map(|c| c.designator.clone()).collect()
    };
    assert_eq!(names(&back), ["MH1"]);
    assert_eq!(back.tracks().len(), b.tracks().len());
    // a second save changes nothing
    let again = t.save(&back, &saved).unwrap();
    assert_eq!(streams(&again), streams(&saved));
}

#[test]
fn a_copy_of_a_deleted_component_is_saved() {
    let t = Tmp::new("cut_component");
    let file = listed(&t);
    let b = read(&file);
    let r1 = b.components().iter().find(|c| c.designator == "R1");
    let r1 = r1.unwrap().clone();
    let mut e = BoardBuilder::from_board(without(&b, "R1"));
    let copy = e.add_component_copy(&r1, &b.component_parts(r1.id));
    e.component_mut(copy).unwrap().designator = "R9".into();
    for x in b.component_parts(r1.id).texts {
        let new = e.board().component_parts(copy).texts;
        let new = new.iter().find(|n| n.role == x.role).unwrap().id;
        if x.text == "R1" {
            e.text_mut(new).unwrap().text = "R9".into();
        }
    }
    e.translate(copy, Point::new(mil(100.0), mil(-200.0)));
    let edited = e.build();
    let saved = t.save(&edited, &file).unwrap();
    let back = read(&saved);
    let r9 = back.components().iter().find(|c| c.designator == "R9");
    let r9 = r9.unwrap();
    let moved = Point::new(r1.position.x + mil(100.0), r1.position.y - mil(200.0));
    assert_eq!((back.components().len(), r9.position), (2, moved));
    let places = |b: &Board| {
        let pads = b.pads().iter();
        let all = pads.map(|p| {
            (
                p.name.clone(),
                p.position,
                b.net_name(p.net).map(str::to_string),
            )
        });
        all.collect::<Vec<_>>()
    };
    assert_eq!(places(&back), places(&edited));
    // the entries of the pads that stayed are as they were
    let (old, new) = (entries(&file), entries(&saved));
    assert_eq!(new.len(), old.len());
    let kept = old.iter().filter(|(pad, _)| new.contains_key(*pad));
    let kept: Vec<_> = kept.map(|(pad, lists)| (lists, &new[pad])).collect();
    assert_eq!(kept.len(), old.len() - 2);
    assert!(kept.iter().all(|(a, b)| a == b));
}

#[test]
fn a_list_record_without_a_readable_index_refuses_the_deletion() {
    let t = Tmp::new("delete_component_bad");
    let file = with_stream(&listed(&t), "/UniqueIDPrimitiveInformation/Data", |d| {
        let key = b"PRIMITIVEINDEX=";
        let at = d.windows(key.len()).position(|w| w == key).unwrap();
        d[at + key.len()] = b'x';
    });
    let why = removal_refusal(&file).expect("known before anything is deleted");
    let refused = t.save(&without(&read(&file), "R1"), &file).unwrap_err();
    assert!(refused.contains(&why), "{refused}");
}

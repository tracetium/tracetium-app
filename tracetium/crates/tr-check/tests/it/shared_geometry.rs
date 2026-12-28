//! The batch check makes the geometry of the board out of the geometry of the board with poured copper as regions. It
//! must be what a new build gives: the same objects, and the same order of every answer, since a check may name the
//! first object it meets.
use tr_check::batch::poured_board;
use tr_geom::board::GeomBoard;
use tr_geom::model::{from_model, with_other_objects, ModelClearance, PourCache};
use tr_geom::shape::{BBox, Pt, MM};
use tr_geom::synth::{generate, GenSpec};
use tr_model::{Board, BoardBuilder, CopperKind, Layer, ObjectId, PourSettings, StackEntry};

/// A generated four-layer board; its two outer layers are poured, a third pour has nothing in it and a fourth was
/// never poured.
fn poured_synth(seed: u64) -> Board {
    let spec = GenSpec {
        n_layers: 4,
        size: 20 * MM,
        pads: 60,
        tracks: 300,
        vias: 30,
        nets: 12,
        seed,
    };
    let made = generate(&spec);
    let mut b = BoardBuilder::from_board(made.board);
    let all = b.board().outline().clone();
    for (name, layer) in [("TOP", 0), ("BOTTOM", 3), ("EMPTY", 1), ("OPEN", 2)] {
        let l = Layer::Copper(layer);
        b.add_polygon(
            name,
            l,
            all.clone(),
            Some(made.gnd),
            PourSettings::default(),
        );
    }
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    PourCache::new(PourCache::RECOMMENDED_TILE).pour_all(&mut g, &mut b, &rule);
    let ids: Vec<_> = b.board().polygons().iter().map(|p| p.id).collect();
    b.polygon_mut(ids[2]).unwrap().fill = Some(Vec::new());
    b.polygon_mut(ids[3]).unwrap().fill = None;
    b.build()
}

/// Every object, and the answers of the index in their order.
fn everything(g: &GeomBoard) -> (Vec<String>, Vec<Vec<u64>>) {
    let objects = g.iter().map(|o| format!("{o:?}")).collect();
    let mut answers = Vec::new();
    for l in 0..g.n_layers {
        let mut pairs = Vec::new();
        g.index
            .candidate_pairs(l, MM / 5, |a, b| pairs.extend([a, b]));
        answers.push(pairs);
        for i in 0..100 {
            let at = Pt::new((i % 10) * 2 * MM, (i / 10) * 2 * MM);
            let near = BBox::around(at, 3 * MM, 2 * MM);
            answers.push(g.index.query_box(l, near).collect());
            answers.push(g.index.nearest_iter(l, at).map(|x| x.0).take(9).collect());
        }
    }
    (objects, answers)
}

/// How many objects the board and the board with regions do not share.
fn compare(name: &str, board: &Board) -> usize {
    let (poured, owner) = poured_board(board);
    let regions = owner.keys().map(|id| ObjectId(*id));
    let pours = board.polygons().iter().filter(|p| p.fill.is_some());
    let pours: Vec<ObjectId> = pours.map(|p| p.id.into()).collect();
    let exchanged = owner.len() + pours.len();
    let made = with_other_objects(from_model(&poured), board, regions, pours.into_iter());
    let new = from_model(board);
    assert_eq!(
        (made.len(), made.outline),
        (new.len(), new.outline),
        "{name}"
    );
    let (made, new) = (everything(&made), everything(&new));
    assert_eq!(made.0, new.0, "objects of {name}");
    assert_eq!(made.1, new.1, "answers of the index of {name}");
    exchanged
}

#[test]
fn the_board_made_from_the_poured_one_is_the_board() {
    for seed in 1..6 {
        let board = poured_synth(seed);
        let exchanged = compare(&format!("board {seed}"), &board);
        assert!(exchanged > 3, "regions and pours: {exchanged}");
    }
    let dir = std::env::temp_dir().join(format!("tr-shared-geometry-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (sample, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo", &bytes).unwrap();
    assert!(compare("the sample board", &sample) >= 2);
}

/// Plane copper depends on the objects in it, a missing outline on all of them: such a board is built anew.
#[test]
fn a_board_with_a_plane_or_without_an_outline_is_built_anew() {
    let mut b = BoardBuilder::from_board(poured_synth(7));
    b.outline(tr_model::Contour::default());
    compare("no outline", b.board());
    let mut b = BoardBuilder::from_board(poured_synth(8));
    let mut stackup = b.board().stackup().clone();
    for e in &mut stackup.entries {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            (*kind, *plane_net) = (CopperKind::Plane, Some("GND".into()));
        }
    }
    b.stackup(stackup);
    let geometry = from_model(b.board());
    assert!(geometry.plane_objs().count() > 0, "plane copper");
    compare("a plane", b.board());
}

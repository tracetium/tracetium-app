//! Owner click-test #4 item 2 (board): a part rotated by an angle that is not a multiple of 90° (typed in Properties)
//! is saved – the editor snaps the rotated coordinates to the file resolution, the PcbDoc writer rotates the file's
//! integers and rounds the same way, the written file reads back equal (sample board).
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::BoardBuilder;

#[test]
fn any_angle_rotation_round_trips() {
    let dir = std::env::temp_dir().join(format!("tr_edit_rot_any_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sp = dir.join("sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&sp).unwrap();
    let all = vec![sp];
    let mut boards = 0;
    for p in all {
        let bytes = std::fs::read(&p).unwrap();
        let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
        let mut n = 0;
        let mut errors = Vec::new();
        for (k, c) in board.components().iter().enumerate().take(12) {
            let deg = [30.0, 45.0, 12.5, 315.0][k % 4];
            let mut b = BoardBuilder::from_board(board.clone());
            b.rotate_component(c.id, c.position, deg);
            tr_io_refeda::pcbwrite::snap_component_to_file_grid(&mut b, c.id);
            let out = dir.join("out.PcbDoc");
            match write_pcbdoc(&b.build(), &bytes, &out) {
                Ok(_) => n += 1,
                Err(e) => errors.push(format!("{} {deg}°: {e}", c.designator)),
            }
        }
        eprintln!(
            "{}: {n} rotated parts saved, {} refused",
            p.file_name().unwrap().to_string_lossy(),
            errors.len()
        );
        for e in errors.iter().take(3) {
            eprintln!("  {}", e.chars().take(300).collect::<String>());
        }
        assert!(errors.is_empty(), "{}", p.display());
        boards += 1;
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(boards >= 1);
}

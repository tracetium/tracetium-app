//! Synthetic sheet for the oracle question "which file value of a text frame's `Alignment` means left / centre /
//! right" (oracle lane request A20261109T0822 (a)). Three frames, identical except `Alignment` (absent, 1, 2), and the
//! same three as text strings' `Justification` for contrast is NOT included (separate question). No private data.
//! Usage: `cargo run -p tr-io-refeda --example synth_textframe_align -- <out.SchDoc>`
fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output SchDoc path"));
    tr_io_refeda::sample::write_schdoc_records(
        &out,
        &[
            "|RECORD=28|OwnerPartId=-1|Location.X=100|Location.Y=600|Corner.X=500|Corner.Y=700|Color=0|AreaColor=16777215|IsSolid=T|ShowBorder=T|FontID=1|TextColor=0|WordWrap=T|ClipToRect=T|TextMargin_Frac=5|Text=ALIGN_ABSENT",
            "|RECORD=28|OwnerPartId=-1|Location.X=100|Location.Y=400|Corner.X=500|Corner.Y=500|Color=0|AreaColor=16777215|IsSolid=T|ShowBorder=T|FontID=1|TextColor=0|WordWrap=T|ClipToRect=T|TextMargin_Frac=5|Alignment=1|Text=ALIGN_1",
            "|RECORD=28|OwnerPartId=-1|Location.X=100|Location.Y=200|Corner.X=500|Corner.Y=300|Color=0|AreaColor=16777215|IsSolid=T|ShowBorder=T|FontID=1|TextColor=0|WordWrap=T|ClipToRect=T|TextMargin_Frac=5|Alignment=2|Text=ALIGN_2",
        ],
    )
    .expect("write SchDoc");
    println!("{}", out.display());
}

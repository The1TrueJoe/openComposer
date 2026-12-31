//! Fragmented MP4 for one live video track, the form a `<video>` element's Media Source takes:
//! an init segment (`ftyp` + `moov` with the codec's sample entry) and then one `moof` + `mdat`
//! per frame. The camera's frames arrive as H.264 or H.265 access units with 4-byte length
//! prefixes (what the sample entry's `avcC`/`hvcC` says), so nothing is re-encoded.
//!
//! What it is not: a general MP4 writer. One track, no audio, no edit lists, and decode time is
//! presentation time (no composition offsets), which holds for streams without B-frames; the
//! live view refuses streams whose timestamps go backwards.

/// A box: 4-byte size, 4-byte type, body.
fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(body.len() + 8);
    b.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    b.extend_from_slice(kind);
    b.extend_from_slice(body);
    b
}

/// A full box: a box whose body starts with a version byte and 24 bits of flags.
fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(body.len() + 4);
    v.push(version);
    v.extend_from_slice(&flags.to_be_bytes()[1..]);
    v.extend_from_slice(body);
    bx(kind, &v)
}

const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

fn matrix(b: &mut Vec<u8>) {
    for m in MATRIX {
        b.extend_from_slice(&m.to_be_bytes());
    }
}

const TRACK: u32 = 1;

/// The init segment. `sample_entry` is the whole `avc1`/`hvc1` box; `timescale` is the
/// stream's clock rate (90 kHz for RTP video).
pub fn init_segment(sample_entry: &[u8], width: u32, height: u32, timescale: u32) -> Vec<u8> {
    let mut ftyp = Vec::new();
    ftyp.extend_from_slice(b"iso5");
    ftyp.extend_from_slice(&512u32.to_be_bytes());
    for brand in [b"iso5", b"iso6", b"mp41"] {
        ftyp.extend_from_slice(brand);
    }

    let mut mvhd = Vec::new();
    mvhd.extend_from_slice(&[0; 8]); // creation, modification
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.extend_from_slice(&0u32.to_be_bytes()); // duration: unknown (live)
    mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
    mvhd.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
    mvhd.extend_from_slice(&[0; 10]);
    matrix(&mut mvhd);
    mvhd.extend_from_slice(&[0; 24]);
    mvhd.extend_from_slice(&(TRACK + 1).to_be_bytes());

    let mut tkhd = Vec::new();
    tkhd.extend_from_slice(&[0; 8]);
    tkhd.extend_from_slice(&TRACK.to_be_bytes());
    tkhd.extend_from_slice(&[0; 4]);
    tkhd.extend_from_slice(&0u32.to_be_bytes()); // duration
    tkhd.extend_from_slice(&[0; 8]);
    tkhd.extend_from_slice(&[0; 4]); // layer, alternate group
    tkhd.extend_from_slice(&[0; 4]); // volume (video: 0), reserved
    matrix(&mut tkhd);
    tkhd.extend_from_slice(&(width << 16).to_be_bytes());
    tkhd.extend_from_slice(&(height << 16).to_be_bytes());

    let mut mdhd = Vec::new();
    mdhd.extend_from_slice(&[0; 8]);
    mdhd.extend_from_slice(&timescale.to_be_bytes());
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&0x55c4u16.to_be_bytes()); // "und"
    mdhd.extend_from_slice(&[0; 2]);

    let mut hdlr = Vec::new();
    hdlr.extend_from_slice(&[0; 4]);
    hdlr.extend_from_slice(b"vide");
    hdlr.extend_from_slice(&[0; 12]);
    hdlr.extend_from_slice(b"Video\0");

    let vmhd = full(b"vmhd", 0, 1, &[0; 8]);
    let dref = full(b"dref", 0, 0, &[&1u32.to_be_bytes()[..], &full(b"url ", 0, 1, &[])[..]].concat());
    let dinf = bx(b"dinf", &dref);
    let stsd = full(b"stsd", 0, 0, &[&1u32.to_be_bytes()[..], sample_entry].concat());
    let empty = 0u32.to_be_bytes();
    let stbl = bx(
        b"stbl",
        &[
            stsd,
            full(b"stts", 0, 0, &empty),
            full(b"stsc", 0, 0, &empty),
            full(b"stsz", 0, 0, &[0u8; 8]),
            full(b"stco", 0, 0, &empty),
        ]
        .concat(),
    );
    let minf = bx(b"minf", &[vmhd, dinf, stbl].concat());
    let mdia = bx(b"mdia", &[full(b"mdhd", 0, 0, &mdhd), full(b"hdlr", 0, 0, &hdlr), minf].concat());
    let trak = bx(b"trak", &[full(b"tkhd", 0, 3, &tkhd), mdia].concat());

    let mut trex = Vec::new();
    trex.extend_from_slice(&TRACK.to_be_bytes());
    trex.extend_from_slice(&1u32.to_be_bytes()); // sample description 1
    trex.extend_from_slice(&[0; 12]);
    let mvex = bx(b"mvex", &full(b"trex", 0, 0, &trex));

    let moov = bx(b"moov", &[full(b"mvhd", 0, 0, &mvhd), trak, mvex].concat());
    [bx(b"ftyp", &ftyp), moov].concat()
}

/// sample_depends_on = 2 (depends on nothing).
const KEY_FLAGS: u32 = 0x0200_0000;
/// sample_depends_on = 1, sample_is_non_sync_sample.
const DELTA_FLAGS: u32 = 0x0101_0000;

/// One frame as a fragment. `sequence` counts from 1; `decode_time` and `duration` are in the
/// init segment's timescale.
pub fn fragment(sequence: u32, decode_time: u64, duration: u32, key: bool, frame: &[u8]) -> Vec<u8> {
    let tfhd = full(b"tfhd", 0, 0x02_0000, &TRACK.to_be_bytes()); // default-base-is-moof
    let tfdt = full(b"tfdt", 1, 0, &decode_time.to_be_bytes());
    // trun: data offset, then per sample duration, size and flags.
    let trun_len = 8 + 4 + 4 + 12 + 4;
    let traf_len = 8 + tfhd.len() + tfdt.len() + trun_len;
    let moof_len = 8 + 16 + traf_len;
    let mut trun = Vec::new();
    trun.extend_from_slice(&1u32.to_be_bytes());
    trun.extend_from_slice(&((moof_len + 8) as u32).to_be_bytes());
    trun.extend_from_slice(&duration.to_be_bytes());
    trun.extend_from_slice(&(frame.len() as u32).to_be_bytes());
    trun.extend_from_slice(&(if key { KEY_FLAGS } else { DELTA_FLAGS }).to_be_bytes());
    let trun = full(b"trun", 0, 0x0001 | 0x0100 | 0x0200 | 0x0400, &trun);
    let traf = bx(b"traf", &[tfhd, tfdt, trun].concat());
    let moof = bx(b"moof", &[full(b"mfhd", 0, 0, &sequence.to_be_bytes()), traf].concat());
    debug_assert_eq!(moof.len(), moof_len);
    let mut out = moof;
    out.extend_from_slice(&((frame.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(b"mdat");
    out.extend_from_slice(frame);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (type, start, end) of each box at this level.
    fn boxes(b: &[u8]) -> Vec<(String, usize, usize)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i + 8 <= b.len() {
            let n = u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize;
            assert!(n >= 8 && i + n <= b.len(), "box at {i} of size {n} overruns {}", b.len());
            out.push((String::from_utf8_lossy(&b[i + 4..i + 8]).into_owned(), i, i + n));
            i += n;
        }
        assert_eq!(i, b.len(), "trailing bytes");
        out
    }

    fn child<'a>(b: &'a [u8], path: &[&str]) -> &'a [u8] {
        let mut cur = b;
        for p in path {
            let (_, s, e) = boxes(cur).into_iter().find(|(k, _, _)| k == p).unwrap_or_else(|| panic!("no {p}"));
            cur = &cur[s + 8..e];
        }
        cur
    }

    #[test]
    fn the_init_segment_nests_like_iso_bmff() {
        let entry = bx(b"avc1", &[0; 78]);
        let init = init_segment(&entry, 1280, 720, 90_000);
        let top: Vec<String> = boxes(&init).into_iter().map(|b| b.0).collect();
        assert_eq!(top, ["ftyp", "moov"]);
        let moov = child(&init, &["moov"]);
        let kids: Vec<String> = boxes(moov).into_iter().map(|b| b.0).collect();
        assert_eq!(kids, ["mvhd", "trak", "mvex"]);
        // The sample entry sits inside stsd after its entry count.
        let stsd = child(&init, &["moov", "trak", "mdia", "minf", "stbl", "stsd"]);
        assert_eq!(&stsd[4..8], &1u32.to_be_bytes());
        assert_eq!(&stsd[8..], &entry[..]);
        // Width and height in tkhd are 16.16 fixed point, in its last 8 bytes.
        let tkhd = child(&init, &["moov", "trak", "tkhd"]);
        assert_eq!(&tkhd[tkhd.len() - 8..], &[0x05, 0x00, 0, 0, 0x02, 0xd0, 0, 0]);
        let mdhd = child(&init, &["moov", "trak", "mdia", "mdhd"]);
        assert_eq!(&mdhd[12..16], &90_000u32.to_be_bytes());
    }

    #[test]
    fn a_fragment_points_at_its_frame() {
        let frame = [0u8, 0, 0, 3, 0x65, 0x88, 0x84];
        let f = fragment(7, 180_000, 3000, true, &frame);
        let top = boxes(&f);
        assert_eq!(top.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["moof", "mdat"]);
        let trun = child(&f, &["moof", "traf", "trun"]);
        // data_offset: from the start of moof to the first byte of the frame.
        let offset = u32::from_be_bytes(trun[8..12].try_into().unwrap()) as usize;
        assert_eq!(&f[offset..], &frame);
        assert_eq!(u32::from_be_bytes(trun[12..16].try_into().unwrap()), 3000);
        assert_eq!(u32::from_be_bytes(trun[16..20].try_into().unwrap()), frame.len() as u32);
        assert_eq!(u32::from_be_bytes(trun[20..24].try_into().unwrap()), KEY_FLAGS);
        let tfdt = child(&f, &["moof", "traf", "tfdt"]);
        assert_eq!(tfdt[0], 1);
        assert_eq!(u64::from_be_bytes(tfdt[4..12].try_into().unwrap()), 180_000);
        let mfhd = child(&f, &["moof", "mfhd"]);
        assert_eq!(&mfhd[4..8], &7u32.to_be_bytes());
        let delta = fragment(8, 183_000, 3000, false, &frame);
        let trun = child(&delta, &["moof", "traf", "trun"]);
        assert_eq!(u32::from_be_bytes(trun[20..24].try_into().unwrap()), DELTA_FLAGS);
    }
}

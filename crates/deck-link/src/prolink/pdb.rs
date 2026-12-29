//! The tracks table of rekordbox's `export.pdb` on a player's media (DeviceSQL; layout as in Deep Symmetry's
//! crate-digger, `docs/prodjlink-notes.md`): track ID -> title, length and the path of its analysis files.

/// One track row, as far as we use it.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub id: u32,
    pub title: String,
    /// Seconds.
    pub duration: u16,
    /// `/PIONEER/USBANLZ/…/ANLZ0000.DAT`; the `.EXT` and `.2EX` files are beside it.
    pub analyze_path: String,
}

const TRACKS: u32 = 0;
const PAGE_HEADER: usize = 0x28;
/// Page flag of index pages (no rows).
const INDEX_PAGE: u8 = 0x40;
/// Row group: 16 offsets, a presence bitmap and an unused u16, from the end of the page backwards.
const GROUP: usize = 0x24;
const STRING_TITLE: usize = 17;
const STRING_ANALYZE_PATH: usize = 14;

fn u16le(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]]))
}

fn u32le(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}

/// A DeviceSQL string: short ASCII (odd kind byte, length in it), long ASCII (0x40) or long UTF-16LE (0x90).
fn string(b: &[u8], at: usize) -> Option<String> {
    let kind = *b.get(at)?;
    if kind & 1 == 1 {
        let n = (kind >> 1) as usize;
        return b
            .get(at + 1..at + n)
            .map(|s| s.iter().map(|&c| c as char).collect());
    }
    let n = (u16le(b, at + 1)? as usize).checked_sub(4)?;
    let s = b.get(at + 4..at + 4 + n)?;
    match kind {
        0x40 => Some(s.iter().map(|&c| c as char).collect()),
        0x90 => Some(String::from_utf16_lossy(
            &s.as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect::<Vec<_>>(),
        )),
        _ => None,
    }
}

fn track_row(b: &[u8], at: usize) -> Option<Track> {
    let s = |i: usize| string(b, at + u16le(b, at + 0x5e + i * 2)? as usize);
    Some(Track {
        id: u32le(b, at + 0x48)?,
        duration: u16le(b, at + 0x54)?,
        title: s(STRING_TITLE)?,
        analyze_path: s(STRING_ANALYZE_PATH)?,
    })
}

/// All tracks of an export.pdb.
pub fn tracks(b: &[u8]) -> Result<Vec<Track>, String> {
    let page_len = u32le(b, 4).ok_or("too short")? as usize;
    let tables = u32le(b, 8).ok_or("too short")? as usize;
    if page_len < 0x100 || tables > 64 {
        return Err(format!(
            "not an export.pdb (page length {page_len}, {tables} tables)"
        ));
    }
    let (first, last) = (0..tables)
        .map(|i| 0x1c + i * 16)
        .find(|&o| u32le(b, o) == Some(TRACKS))
        .and_then(|o| Some((u32le(b, o + 8)?, u32le(b, o + 12)?)))
        .ok_or("no tracks table")?;
    let mut out = Vec::new();
    let mut page = first;
    for _ in 0..b.len() / page_len + 1 {
        let po = page as usize * page_len;
        let p = b.get(po..po + page_len).ok_or("page outside the file")?;
        let small = p[0x18] as usize;
        let large = u16le(p, 0x22).unwrap_or(0) as usize;
        let rows = if large > small && large != 0x1fff {
            large
        } else {
            small
        };
        if p[0x1b] & INDEX_PAGE == 0 && u32le(p, 8) == Some(TRACKS) {
            for g in 0..rows.div_ceil(16) {
                let end = page_len - g * GROUP;
                let present = u16le(p, end - 4).unwrap_or(0);
                for r in 0..16.min(rows - g * 16) {
                    if present & (1 << r) == 0 {
                        continue;
                    }
                    let Some(off) = u16le(p, end - 6 - r * 2) else {
                        continue;
                    };
                    if let Some(t) = track_row(p, PAGE_HEADER + off as usize) {
                        out.push(t);
                    }
                }
            }
        }
        if page == last {
            break;
        }
        page = u32le(p, 0x0c).ok_or("bad page")?;
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn short(s: &str) -> Vec<u8> {
        let mut v = vec![((s.len() as u8 + 1) << 1) | 1];
        v.extend_from_slice(s.as_bytes());
        v
    }

    fn long16(s: &str) -> Vec<u8> {
        let d: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let mut v = vec![0x90];
        v.extend_from_slice(&(d.len() as u16 + 4).to_le_bytes());
        v.push(0);
        v.extend_from_slice(&d);
        v
    }

    /// A track row: fixed part (0x5e bytes), 21 string offsets, then the strings.
    fn row(id: u32, duration: u16, title: Vec<u8>, path: Vec<u8>) -> Vec<u8> {
        let mut r = vec![0u8; 0x5e + 21 * 2];
        r[0x48..0x4c].copy_from_slice(&id.to_le_bytes());
        r[0x54..0x56].copy_from_slice(&duration.to_le_bytes());
        let empty = r.len();
        r.push(0x03); // empty short string
        for i in 0..21 {
            r[0x5e + i * 2..0x60 + i * 2].copy_from_slice(&(empty as u16).to_le_bytes());
        }
        for (i, s) in [(STRING_TITLE, title), (STRING_ANALYZE_PATH, path)] {
            let at = r.len() as u16;
            r[0x5e + i * 2..0x60 + i * 2].copy_from_slice(&at.to_le_bytes());
            r.extend_from_slice(&s);
        }
        r
    }

    /// A file with a header page and one data page of the tracks table holding `rows` (one absent).
    pub(crate) fn pdb(rows: &[Vec<u8>]) -> Vec<u8> {
        let pl = 4096;
        let mut b = vec![0u8; pl * 2];
        b[4..8].copy_from_slice(&(pl as u32).to_le_bytes());
        b[8..12].copy_from_slice(&1u32.to_le_bytes());
        b[0x1c..0x20].copy_from_slice(&TRACKS.to_le_bytes());
        b[0x24..0x28].copy_from_slice(&1u32.to_le_bytes()); // first page
        b[0x28..0x2c].copy_from_slice(&1u32.to_le_bytes()); // last page
        let p = &mut b[pl..];
        p[8..12].copy_from_slice(&TRACKS.to_le_bytes());
        p[0x18] = rows.len() as u8 + 1;
        let mut heap = PAGE_HEADER;
        let mut present = 0u16;
        for (i, r) in rows.iter().enumerate() {
            let slot = if i == 0 { 0 } else { i + 1 }; // row 1 is left out (deleted)
            p[heap..heap + r.len()].copy_from_slice(r);
            let off = (heap - PAGE_HEADER) as u16;
            p[pl - 6 - slot * 2..pl - 4 - slot * 2].copy_from_slice(&off.to_le_bytes());
            present |= 1 << slot;
            heap += r.len().next_multiple_of(4);
        }
        p[pl - 4..pl - 2].copy_from_slice(&present.to_le_bytes());
        b
    }

    #[test]
    fn reads_track_rows() {
        let f = pdb(&[
            row(
                78,
                479,
                short("Namatik (Original Mix)"),
                short("/PIONEER/USBANLZ/P008/000280B8/ANLZ0000.DAT"),
            ),
            row(
                5,
                432,
                long16("Drágonfly"),
                short("/PIONEER/USBANLZ/P000/0002C13A/ANLZ0000.DAT"),
            ),
        ]);
        let t = tracks(&f).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].id, 78);
        assert_eq!(t[0].title, "Namatik (Original Mix)");
        assert_eq!(t[0].duration, 479);
        assert_eq!(
            t[0].analyze_path,
            "/PIONEER/USBANLZ/P008/000280B8/ANLZ0000.DAT"
        );
        assert_eq!(t[1].title, "Drágonfly");
    }

    #[test]
    fn refuses_other_files() {
        assert!(tracks(&[0u8; 16]).is_err());
        assert!(tracks(&vec![0u8; 8192]).is_err());
    }
}

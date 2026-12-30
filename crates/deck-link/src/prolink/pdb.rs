//! The tracks table of rekordbox's `export.pdb` on a player's media (DeviceSQL; layout as in Deep Symmetry's
//! crate-digger, `docs/prodjlink-notes.md`): track ID -> title, artist, length and the path of its analysis files.

/// One track row, as far as we use it.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub id: u32,
    pub title: String,
    /// Empty if the track has none.
    pub artist: String,
    /// Seconds.
    pub duration: u16,
    /// `/PIONEER/USBANLZ/…/ANLZ0000.DAT`; the `.EXT` and `.2EX` files are beside it.
    pub analyze_path: String,
}

const TRACKS: u32 = 0;
const ARTISTS: u32 = 2;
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

/// A track row and its artist ID (0: none).
fn track_row(b: &[u8], at: usize) -> Option<(Track, u32)> {
    let s = |i: usize| string(b, at + u16le(b, at + 0x5e + i * 2)? as usize);
    let t = Track {
        id: u32le(b, at + 0x48)?,
        artist: String::new(),
        duration: u16le(b, at + 0x54)?,
        title: s(STRING_TITLE)?,
        analyze_path: s(STRING_ANALYZE_PATH)?,
    };
    Some((t, u32le(b, at + 0x44)?))
}

/// An artist row: ID at 4; the name's offset at 9 (one byte), or at 0x0a (two bytes) in rows of subtype 0x64.
fn artist_row(b: &[u8], at: usize) -> Option<(u32, String)> {
    let ofs = if u16le(b, at)? == 0x64 {
        u16le(b, at + 0x0a)? as usize
    } else {
        *b.get(at + 9)? as usize
    };
    Some((u32le(b, at + 4)?, string(b, at + ofs)?))
}

/// The start of every row of `table` (absolute offsets in the file).
fn rows(b: &[u8], page_len: usize, tables: usize, table: u32) -> Result<Vec<usize>, String> {
    let (first, last) = (0..tables)
        .map(|i| 0x1c + i * 16)
        .find(|&o| u32le(b, o) == Some(table))
        .and_then(|o| Some((u32le(b, o + 8)?, u32le(b, o + 12)?)))
        .ok_or(format!("no table {table}"))?;
    let mut out = Vec::new();
    let mut page = first;
    for _ in 0..b.len() / page_len + 1 {
        let po = page as usize * page_len;
        let p = b.get(po..po + page_len).ok_or("page outside the file")?;
        let small = p[0x18] as usize;
        let large = u16le(p, 0x22).unwrap_or(0) as usize;
        let n = if large > small && large != 0x1fff {
            large
        } else {
            small
        };
        if p[0x1b] & INDEX_PAGE == 0 && u32le(p, 8) == Some(table) {
            for g in 0..n.div_ceil(16) {
                let end = page_len - g * GROUP;
                let present = u16le(p, end - 4).unwrap_or(0);
                for r in 0..16.min(n - g * 16) {
                    if present & (1 << r) == 0 {
                        continue;
                    }
                    if let Some(off) = u16le(p, end - 6 - r * 2) {
                        out.push(po + PAGE_HEADER + off as usize);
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

/// All tracks of an export.pdb.
pub fn tracks(b: &[u8]) -> Result<Vec<Track>, String> {
    let page_len = u32le(b, 4).ok_or("too short")? as usize;
    let tables = u32le(b, 8).ok_or("too short")? as usize;
    if page_len < 0x100 || tables > 64 {
        return Err(format!(
            "not an export.pdb (page length {page_len}, {tables} tables)"
        ));
    }
    let artists: std::collections::HashMap<u32, String> = rows(b, page_len, tables, ARTISTS)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|o| artist_row(b, o))
        .collect();
    let mut out = Vec::new();
    for o in rows(b, page_len, tables, TRACKS).map_err(|_| "no tracks table")? {
        if let Some((mut t, artist)) = track_row(b, o) {
            t.artist = artists.get(&artist).cloned().unwrap_or_default();
            out.push(t);
        }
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
        r[0x44..0x48].copy_from_slice(&id.to_le_bytes()); // artist ID = track ID in these tests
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

    /// An artist row of subtype 0x60 (name offset in one byte).
    fn artist(id: u32, name: Vec<u8>) -> Vec<u8> {
        let mut r = vec![0u8; 0x0a];
        r[0..2].copy_from_slice(&0x60u16.to_le_bytes());
        r[4..8].copy_from_slice(&id.to_le_bytes());
        r[8] = 3;
        r[9] = 0x0a;
        r.extend_from_slice(&name);
        r
    }

    /// A file with a header page and one data page of the tracks table holding `rows` (one absent).
    pub(crate) fn pdb(rows: &[Vec<u8>]) -> Vec<u8> {
        pdb_with(&[(TRACKS, rows.to_vec())])
    }

    /// A header page and one data page per table.
    fn pdb_with(tables: &[(u32, Vec<Vec<u8>>)]) -> Vec<u8> {
        let pl = 4096;
        let mut b = vec![0u8; pl * (1 + tables.len())];
        b[4..8].copy_from_slice(&(pl as u32).to_le_bytes());
        b[8..12].copy_from_slice(&(tables.len() as u32).to_le_bytes());
        for (n, (table, rows)) in tables.iter().enumerate() {
            let h = 0x1c + n * 16;
            let page = n as u32 + 1;
            b[h..h + 4].copy_from_slice(&table.to_le_bytes());
            b[h + 8..h + 12].copy_from_slice(&page.to_le_bytes()); // first page
            b[h + 12..h + 16].copy_from_slice(&page.to_le_bytes()); // last page
            page_of(
                &mut b[pl * page as usize..pl * (page as usize + 1)],
                *table,
                rows,
            );
        }
        b
    }

    fn page_of(p: &mut [u8], table: u32, rows: &[Vec<u8>]) {
        let pl = p.len();
        p[8..12].copy_from_slice(&table.to_le_bytes());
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
        assert_eq!(t[0].artist, "", "no artists table");
    }

    #[test]
    fn tracks_get_their_artist() {
        let f = pdb_with(&[
            (ARTISTS, vec![artist(78, short("Alan Cerra"))]),
            (
                TRACKS,
                vec![
                    row(78, 479, short("Namatik"), short("/a.DAT")),
                    row(5, 1, short("X"), short("/b.DAT")),
                ],
            ),
        ]);
        let t = tracks(&f).unwrap();
        assert_eq!(
            (t[0].title.as_str(), t[0].artist.as_str()),
            ("Namatik", "Alan Cerra")
        );
        assert_eq!(t[1].artist, "", "unknown artist ID");
    }

    #[test]
    fn refuses_other_files() {
        assert!(tracks(&[0u8; 16]).is_err());
        assert!(tracks(&vec![0u8; 8192]).is_err());
    }
}

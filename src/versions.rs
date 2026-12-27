//! The same chapter made by more than one group: Lumen shows it once, counts it once and goes on with the next chapter, not with
//! the same one by somebody else. `items.twin` is the number of the first of them (0: there's only one).

use crate::App;
use rusqlite::{params, Connection};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chapter { pub id: i64, pub title: String, pub num: f64, pub group: String, pub read: bool, pub position: f64, pub last: i64, pub done: bool, pub twin: i64 }

/// "Vol. 2", "S3", "Season 3": numbers that begin again at 1 there are other chapters.
fn part(title: &str) -> (Option<u32>, Option<u32>) {
    let n = |c: Option<regex::Captures>| c.and_then(|c| c[1].parse().ok());
    (n(crate::re!(r"(?i)\bvol(?:ume)?s?[\s.:]*0*(\d{1,3})").captures(title)), n(crate::re!(r"(?i)\bs(?:eason|aison)?[\s.:]*0*(\d{1,2})\b").captures(title)))
}
fn fits(a: &str, b: &str) -> bool {
    let ((v1, s1), (v2, s2)) = (part(a), part(b));
    let same = |a: Option<u32>, b: Option<u32>| a.is_none() || b.is_none() || a == b;
    same(v1, v2) && same(s1, s2)
}

/// Which chapters are the same one: the number is the same, the group isn't.
fn twins(l: &[Chapter]) -> Vec<i64> {
    let mut groups: HashMap<i64, Vec<Vec<usize>>> = HashMap::new();
    for (i, c) in l.iter().enumerate().filter(|(_, c)| c.num >= 0.0) {
        let g = groups.entry((c.num * 1000.0).round() as i64).or_default();
        match g.iter_mut().find(|g| g.iter().all(|j| !l[*j].group.eq_ignore_ascii_case(&c.group) && fits(&l[*j].title, &c.title))) { Some(g) => g.push(i), None => g.push(vec![i]) }
    }
    let mut out = vec![0; l.len()];
    for g in groups.into_values().flatten().filter(|g| g.len() > 1) { for i in &g { out[*i] = l[g[0]].id; } }
    out
}

fn read(c: &Connection, manga: i64) -> Vec<Chapter> {
    let Ok(mut st) = c.prepare_cached("SELECT id, title, COALESCE(chap_num,-1), uploader, watched, position, last_played, status='done', twin FROM items WHERE source_id=?1 ORDER BY idx, id") else { return vec![] };
    st.query_map([manga], |r| Ok(Chapter { id: r.get(0)?, title: r.get(1)?, num: r.get(2)?, group: r.get::<_, String>(3)?.trim().to_string(), read: r.get(4)?, position: r.get(5)?, last: r.get(6)?, done: r.get(7)?, twin: r.get(8)? }))
        .map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
}
/// The chapters of a manga, in reading order.
pub fn list(app: &App, manga: i64) -> Vec<Chapter> { read(&app.db.conn(), manga) }

/// After the chapters were looked up: finds the ones that are the same. A version of a chapter you've read counts as read, and
/// one of a chapter you knew already isn't news.
pub fn mark(c: &Connection, manga: i64) {
    let l = read(c, manga);
    let t = twins(&l);
    for (x, t) in l.iter().zip(&t).filter(|(x, t)| x.twin != **t) { let _ = c.execute("UPDATE items SET twin=?2 WHERE id=?1", params![x.id, t]); }
    if t.iter().all(|t| *t == 0) { return; }
    let _ = c.execute("UPDATE items SET watched=1 WHERE source_id=?1 AND twin>0 AND watched=0 AND twin IN (SELECT twin FROM items WHERE source_id=?1 AND twin>0 AND watched=1)", [manga]);
    let _ = c.execute("UPDATE items SET new_at=0 WHERE source_id=?1 AND twin>0 AND new_at>0 AND (watched=1 OR twin IN (SELECT twin FROM items WHERE source_id=?1 AND twin>0 AND new_at=0)
        OR id NOT IN (SELECT MIN(id) FROM items WHERE source_id=?1 AND twin>0 AND new_at>0 GROUP BY twin))", [manga]);
}

/// One of each chapter, in reading order: the one you're in, else the one on the phone, else by `like` (the group you're reading
/// now), else by the group you read most.
pub fn chosen(l: &[Chapter], like: Option<&str>) -> Vec<usize> {
    let mut love: HashMap<&str, (usize, usize)> = HashMap::new();
    for c in l { let e = love.entry(c.group.as_str()).or_default(); e.0 += (c.last > 0) as usize; e.1 += 1; }
    let (mut out, mut at): (Vec<usize>, HashMap<i64, usize>) = (vec![], HashMap::new());
    let rank = |c: &Chapter| ((c.position > 0.0 && !c.read, if c.read || c.position > 0.0 { c.last } else { 0 }), c.done, like.is_some_and(|g| c.group.eq_ignore_ascii_case(g)), love[c.group.as_str()]);
    for (i, c) in l.iter().enumerate() {
        if c.twin == 0 { out.push(i); continue; }
        match at.get(&c.twin) { None => { at.insert(c.twin, out.len()); out.push(i); } Some(p) => if rank(c) > rank(&l[out[*p]]) { out[*p] = i; } }
    }
    out
}

/// The chapter before and after this one.
pub fn around(l: &[Chapter], id: i64) -> (Option<&Chapter>, Option<&Chapter>) {
    let Some(here) = l.iter().find(|c| c.id == id) else { return (None, None) };
    let one = chosen(l, Some(&here.group));
    let Some(at) = one.iter().position(|i| l[*i].id == id || here.twin > 0 && l[*i].twin == here.twin) else { return (None, None) };
    (at.checked_sub(1).map(|i| &l[one[i]]), one.get(at + 1).map(|i| &l[*i]))
}
/// What comes after this one, for downloading ahead or going on.
pub fn after(l: &[Chapter], id: i64) -> Vec<&Chapter> {
    let Some(here) = l.iter().find(|c| c.id == id) else { return vec![] };
    let one = chosen(l, Some(&here.group));
    let at = one.iter().position(|i| l[*i].id == id || here.twin > 0 && l[*i].twin == here.twin).map_or(one.len(), |i| i + 1);
    one[at..].iter().map(|i| &l[*i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn l(rows: &[(f64, &str, &str)]) -> Vec<Chapter> {
        let mut l: Vec<Chapter> = rows.iter().enumerate().map(|(i, r)| Chapter { id: i as i64 + 1, num: r.0, group: r.1.into(), title: r.2.into(), ..Default::default() }).collect();
        for (c, t) in l.clone().iter().zip(twins(&l)).map(|(c, t)| (c.id, t)) { l[c as usize - 1].twin = t; }
        l
    }
    #[test]
    fn the_same_chapter_by_two_groups() {
        let c = l(&[(1.0, "A", "Ch 1"), (1.0, "B", "Chapter 1"), (2.0, "A", "Ch 2"), (3.0, "B", "Ch 3"), (3.0, "A", "Ch 3: End"), (3.5, "A", "Ch 3.5")]);
        assert_eq!(c.iter().map(|c| c.twin).collect::<Vec<_>>(), [1, 1, 0, 4, 4, 0]);
        let ids = |v: Vec<usize>, l: &[Chapter]| v.into_iter().map(|i| l[i].id).collect::<Vec<_>>();
        assert_eq!(ids(chosen(&c, None), &c), [1, 3, 5, 6], "the group with the most chapters");
        assert_eq!(ids(chosen(&c, Some("B")), &c), [2, 3, 4, 6]);
        let mut d = c.clone();
        d[3].done = true;
        assert_eq!(ids(chosen(&d, Some("A")), &d), [1, 3, 4, 6], "the one on the phone");
        d[4].position = 3.0;
        assert_eq!(ids(chosen(&d, None), &d), [1, 3, 5, 6], "the one you're in");
        assert_eq!((around(&c, 2).0, around(&c, 2).1.map(|c| c.id)), (None, Some(3)), "not the same one again");
        assert_eq!(around(&c, 4).1.map(|c| c.id), Some(6));
        assert_eq!(around(&c, 6).0.map(|c| c.id), Some(5));
        assert_eq!(after(&c, 1).iter().map(|c| c.id).collect::<Vec<_>>(), [3, 5, 6]);
    }
    #[test]
    fn not_the_same_chapter() {
        // numbers that begin again, two parts by one group, no number
        assert!(l(&[(1.0, "A", "Vol.1 Ch.1"), (1.0, "B", "Vol.2 Ch.1")]).iter().all(|c| c.twin == 0));
        assert!(l(&[(1.0, "A", "S1 Ch 1"), (1.0, "B", "Season 2 Chapter 1")]).iter().all(|c| c.twin == 0));
        assert!(l(&[(1.0, "A", "Ch 1 part 1"), (1.0, "a", "Ch 1 part 2")]).iter().all(|c| c.twin == 0));
        assert!(l(&[(-1.0, "A", "Extra"), (-1.0, "B", "Notice")]).iter().all(|c| c.twin == 0));
        assert!(l(&[(1.0, "", "Ch 1"), (1.0, "", "Ch 1")]).iter().all(|c| c.twin == 0));
    }
}

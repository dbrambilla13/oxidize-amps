//! What a sync has to do, from three things: the presets on this computer, what the cloud held at
//! the last sync ([`Link`]) and what it holds now ([`Row`]). No files and no network here.
//!
//! Nothing a player saved is ever dropped: when both sides changed, this computer's version keeps
//! the slot and the other one goes to a free slot.

use std::collections::{BTreeMap, BTreeSet};

use amp_ui::preset::{BANKS, Preset, SLOTS};
use serde::{Deserialize, Serialize};

/// Bank and slot.
pub type Place = (u8, u8);

/// A preset in the cloud.
#[derive(Debug, Clone, Deserialize)]
pub struct Row {
    pub id: String,
    pub bank: u8,
    pub slot: u8,
    pub content: serde_json::Value,
    pub deleted: bool,
    pub rev: u32,
}

/// A preset both sides know: where it is here, and what the cloud was last seen to hold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub place: Place,
    pub id: String,
    pub rev: u32,
    pub content: Preset,
}

/// A change to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Push {
    pub id: String,
    pub place: Place,
    pub content: Preset,
    pub deleted: bool,
    /// The revision it replaces; `None` for a new preset.
    pub base: Option<u32>,
}

#[derive(Debug, Default)]
pub struct Plan {
    /// The presets this computer should have.
    pub local: BTreeMap<Place, Preset>,
    pub links: Vec<Link>,
    pub pushes: Vec<Push>,
    /// Presets left as they are: no free slot for them, or written by a version too new to read.
    pub unresolved: usize,
}

impl Plan {
    fn free(&self, taken: &BTreeSet<Place>) -> Option<Place> {
        (0..BANKS as u8)
            .flat_map(|b| (0..SLOTS as u8).map(move |s| (b, s)))
            .find(|p| !self.local.contains_key(p) && !self.linked(*p) && !taken.contains(p))
    }

    fn linked(&self, place: Place) -> bool {
        self.links.iter().any(|l| l.place == place)
    }

    /// A place holding exactly `content` that no link speaks for yet.
    fn twin(&self, content: &Preset) -> Option<Place> {
        self.local
            .iter()
            .find(|(p, c)| *c == content && !self.linked(**p))
            .map(|(p, _)| *p)
    }

    /// Record a push that went through.
    pub fn sent(links: &mut Vec<Link>, push: Push) {
        links.retain(|l| l.id != push.id);
        if !push.deleted {
            links.push(Link {
                place: push.place,
                id: push.id,
                rev: push.base.unwrap_or(0) + 1,
                content: push.content,
            });
        }
    }
}

/// The name of the other computer's version, within the 24 letters a name may have.
fn other_name(name: &str) -> String {
    let short: String = name.chars().take(16).collect();
    format!("{} (other)", short.trim_end())
}

/// A preset from the cloud, as this version reads it from a file; `None` if it cannot.
fn read(row: &Row) -> Option<Preset> {
    let mut p: Preset = serde_json::from_value(row.content.clone()).ok()?;
    p.upgrade();
    Some(p)
}

pub fn plan(
    local: &BTreeMap<Place, Preset>,
    links: &[Link],
    rows: Vec<Row>,
    mut new_id: impl FnMut() -> String,
) -> Plan {
    let mut out = Plan {
        local: local.clone(),
        ..Plan::default()
    };
    let mut rows: BTreeMap<String, Row> = rows.into_iter().map(|r| (r.id.clone(), r)).collect();
    let mut arriving = Vec::new();
    let mut conflicts = Vec::new();
    // Files are upgraded as they are read: without this every old preset would look edited here.
    let mut links = links.to_vec();
    links.iter_mut().for_each(|l| l.content.upgrade());

    for link in &links {
        // Gone from the cloud altogether: this computer's preset is new to it.
        let Some(row) = rows.remove(&link.id) else {
            continue;
        };
        let Some(content) = read(&row) else {
            out.unresolved += 1;
            out.links.push(link.clone());
            continue;
        };
        let place = link.place;
        let mine = local.get(&place);
        let changed = mine != Some(&link.content);
        let seen = Link {
            rev: row.rev,
            content: content.clone(),
            ..link.clone()
        };
        let push = |content: &Preset, deleted: bool| Push {
            id: link.id.clone(),
            place,
            content: content.clone(),
            deleted,
            base: Some(row.rev),
        };
        if !row.deleted && (row.bank, row.slot) != place {
            // Moved to another slot elsewhere; an edit made here stays, as a preset of its own.
            if !changed {
                out.local.remove(&place);
            }
            arriving.push((row, content));
        } else if !changed {
            if row.deleted {
                out.local.remove(&place);
            } else {
                out.local.insert(place, content);
                out.links.push(seen);
            }
        } else if row.rev == link.rev {
            out.pushes
                .push(push(mine.unwrap_or(&link.content), mine.is_none()));
            out.links.push(seen);
        } else {
            match mine {
                None if row.deleted => {}
                // Deleted on one side and edited on the other: the edit wins.
                None => {
                    out.local.insert(place, content);
                    out.links.push(seen);
                }
                Some(mine) if row.deleted => {
                    out.pushes.push(push(mine, false));
                    out.links.push(seen);
                }
                Some(mine) if *mine == content => out.links.push(seen),
                Some(mine) => {
                    conflicts.push((link.clone(), seen, push(mine, false)));
                    out.links.push(link.clone());
                }
            }
        }
    }

    for row in rows.into_values().filter(|r| !r.deleted) {
        match read(&row) {
            Some(content) => arriving.push((row, content)),
            None => out.unresolved += 1,
        }
    }
    let claimed: BTreeSet<Place> = arriving.iter().map(|(r, _)| (r.bank, r.slot)).collect();
    for (row, content) in arriving {
        let wanted = (row.bank, row.slot);
        let here =
            !out.linked(wanted) && out.local.get(&wanted).is_none_or(|mine| *mine == content);
        let place = if here {
            Some(wanted)
        } else {
            out.twin(&content).or_else(|| out.free(&claimed))
        };
        let Some(place) = place else {
            out.unresolved += 1;
            continue;
        };
        out.local.insert(place, content.clone());
        if place != wanted {
            out.pushes.push(Push {
                id: row.id.clone(),
                place,
                content: content.clone(),
                deleted: false,
                base: Some(row.rev),
            });
        }
        out.links.push(Link {
            place,
            id: row.id,
            rev: row.rev,
            content,
        });
    }

    for (old, seen, push) in conflicts {
        let mut other = seen.content.clone();
        other.name = other_name(&other.name);
        // Already set aside by a sync that did not finish.
        if out.twin(&other).is_none() {
            let Some(place) = out.free(&claimed) else {
                out.unresolved += 1;
                continue;
            };
            out.local.insert(place, other);
        }
        out.links.retain(|l| *l != old);
        out.links.push(seen);
        out.pushes.push(push);
    }

    let new: Vec<(Place, Preset)> = out
        .local
        .iter()
        .filter(|(p, _)| !out.linked(**p))
        .map(|(p, c)| (*p, c.clone()))
        .collect();
    out.pushes
        .extend(new.into_iter().map(|(place, content)| Push {
            id: new_id(),
            place,
            content,
            deleted: false,
            base: None,
        }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str) -> Preset {
        serde_json::from_value(serde_json::json!({
            "version": 2, "name": name, "grid": "g1;1;io;-", "globals": {"gate_threshold": 0.7}
        }))
        .unwrap()
    }

    /// The cloud as the database keeps it: a stale save changes nothing.
    #[derive(Default)]
    struct Cloud(Vec<Row>);

    impl Cloud {
        fn take(&mut self, p: &Push) -> bool {
            let row = Row {
                id: p.id.clone(),
                bank: p.place.0,
                slot: p.place.1,
                content: serde_json::to_value(&p.content).unwrap(),
                deleted: p.deleted,
                rev: p.base.unwrap_or(0) + 1,
            };
            match self.0.iter_mut().find(|r| r.id == p.id) {
                None if p.base.is_none() => self.0.push(row),
                Some(r) if p.base == Some(r.rev) => *r = row,
                _ => return false,
            }
            true
        }
    }

    #[derive(Default)]
    struct Computer {
        name: &'static str,
        local: BTreeMap<Place, Preset>,
        links: Vec<Link>,
        ids: usize,
    }

    impl Computer {
        fn new(name: &'static str) -> Self {
            Self {
                name,
                ..Self::default()
            }
        }
        /// Sync, with the connection lost after `sends` changes.
        fn sync_some(&mut self, cloud: &mut Cloud, sends: usize) -> usize {
            let (name, ids) = (self.name, &mut self.ids);
            let p = plan(&self.local, &self.links, cloud.0.clone(), || {
                *ids += 1;
                format!("{name}{ids}")
            });
            (self.local, self.links) = (p.local, p.links);
            for push in p.pushes.into_iter().take(sends) {
                if cloud.take(&push) {
                    Plan::sent(&mut self.links, push);
                }
            }
            p.unresolved
        }
        fn sync(&mut self, cloud: &mut Cloud) {
            assert_eq!(self.sync_some(cloud, usize::MAX), 0);
        }
        fn save(&mut self, place: Place, name: &str) {
            self.local.insert(place, preset(name));
        }
        fn names(&self) -> Vec<(Place, &str)> {
            self.local
                .iter()
                .map(|(p, c)| (*p, c.name.as_str()))
                .collect()
        }
    }

    fn settle(a: &mut Computer, b: &mut Computer, cloud: &mut Cloud) {
        for _ in 0..2 {
            a.sync(cloud);
            b.sync(cloud);
        }
        assert_eq!(a.local, b.local, "both computers end up the same");
    }

    #[test]
    fn saves_edits_and_deletes_travel() {
        let (mut a, mut b, mut cloud) = (Computer::new("a"), Computer::new("b"), Cloud::default());
        a.save((0, 0), "Clean");
        a.save((1, 3), "Lead");
        settle(&mut a, &mut b, &mut cloud);
        assert_eq!(b.names(), [((0, 0), "Clean"), ((1, 3), "Lead")]);
        b.save((0, 0), "Clean 2");
        b.local.remove(&(1, 3));
        settle(&mut a, &mut b, &mut cloud);
        assert_eq!(a.names(), [((0, 0), "Clean 2")]);
        // Nothing left to send.
        assert!(
            plan(&a.local, &a.links, cloud.0.clone(), String::new)
                .pushes
                .is_empty()
        );
    }

    #[test]
    fn a_new_preset_version_is_no_edit() {
        let old: Preset = serde_json::from_value(serde_json::json!({
            "version": 1, "name": "Echo", "grid": "g1;1;io;d0",
            "blocks": [{"block": "delay", "copy": 0, "values": {"mix": 1.0}}]
        }))
        .unwrap();
        let mut new = old.clone();
        new.upgrade();
        assert_ne!(old, new);
        let (mut a, mut b, mut cloud) = (Computer::new("a"), Computer::new("b"), Cloud::default());
        a.local.insert((0, 0), new);
        settle(&mut a, &mut b, &mut cloud);
        // The last sync was with the app before the update: only the files are read upgraded.
        cloud.0[0].content = serde_json::to_value(&old).unwrap();
        a.links[0].content = old.clone();
        b.links[0].content = old;
        a.sync(&mut cloud);
        assert_eq!(cloud.0[0].rev, 1);
        // An edit on one side is no conflict on the other.
        a.save((0, 0), "Edited");
        a.sync(&mut cloud);
        b.sync(&mut cloud);
        assert_eq!(b.names(), [((0, 0), "Edited")]);
    }

    #[test]
    fn a_preset_changed_on_both_keeps_both() {
        let (mut a, mut b, mut cloud) = (Computer::new("a"), Computer::new("b"), Cloud::default());
        a.save((0, 0), "Clean");
        settle(&mut a, &mut b, &mut cloud);
        a.save((0, 0), "From A");
        b.save((0, 0), "From B");
        a.sync(&mut cloud);
        // B loses the connection before it can send anything, more than once: no extra copies.
        b.sync_some(&mut cloud, 0);
        b.sync_some(&mut cloud, 0);
        settle(&mut a, &mut b, &mut cloud);
        assert_eq!(a.names(), [((0, 0), "From B"), ((0, 1), "From A (other)")]);
    }

    #[test]
    fn an_edit_wins_over_a_delete() {
        for a_deletes in [true, false] {
            let (mut a, mut b) = (Computer::new("a"), Computer::new("b"));
            let mut cloud = Cloud::default();
            a.save((0, 0), "Clean");
            settle(&mut a, &mut b, &mut cloud);
            let (deletes, edits) = if a_deletes {
                (&mut a, &mut b)
            } else {
                (&mut b, &mut a)
            };
            deletes.local.remove(&(0, 0));
            edits.save((0, 0), "Edited");
            settle(&mut a, &mut b, &mut cloud);
            assert_eq!(a.names(), [((0, 0), "Edited")]);
        }
    }

    #[test]
    fn the_first_sync_joins_equal_presets_and_keeps_the_rest() {
        let (mut a, mut b, mut cloud) = (Computer::new("a"), Computer::new("b"), Cloud::default());
        a.save((0, 0), "Same");
        b.save((0, 0), "Same");
        a.save((0, 1), "A only");
        b.save((0, 1), "B only");
        a.sync(&mut cloud);
        b.sync_some(&mut cloud, 0);
        settle(&mut a, &mut b, &mut cloud);
        assert_eq!(
            a.names(),
            [((0, 0), "Same"), ((0, 1), "B only"), ((0, 2), "A only")]
        );
    }

    #[test]
    fn a_preset_moved_online_moves_here() {
        let (mut a, mut b, mut cloud) = (Computer::new("a"), Computer::new("b"), Cloud::default());
        a.save((0, 0), "Clean");
        settle(&mut a, &mut b, &mut cloud);
        (cloud.0[0].bank, cloud.0[0].slot, cloud.0[0].rev) = (2, 5, 2);
        b.save((0, 0), "Edited here");
        settle(&mut a, &mut b, &mut cloud);
        assert_eq!(a.names(), [((0, 0), "Edited here"), ((2, 5), "Clean")]);
    }

    #[test]
    fn with_no_free_slot_nothing_is_overwritten() {
        let (mut a, mut b, mut cloud) = (Computer::new("a"), Computer::new("b"), Cloud::default());
        for bank in 0..BANKS as u8 {
            for slot in 0..SLOTS as u8 {
                a.save((bank, slot), &format!("{bank}{slot}"));
            }
        }
        settle(&mut a, &mut b, &mut cloud);
        a.save((0, 0), "From A");
        a.sync(&mut cloud);
        b.save((0, 0), "From B");
        assert_eq!(b.sync_some(&mut cloud, usize::MAX), 1);
        assert_eq!(b.local[&(0, 0)].name, "From B");
        assert_eq!(cloud.0[0].content["name"], "From A");
        // Room made: both are kept.
        b.local.remove(&(7, 7));
        b.sync_some(&mut cloud, usize::MAX);
        settle(&mut a, &mut b, &mut cloud);
        assert_eq!(a.local[&(7, 7)].name, "From A (other)");
    }

    #[test]
    fn a_preset_too_new_to_read_is_left_alone() {
        let (mut a, mut cloud) = (Computer::new("a"), Cloud::default());
        a.save((0, 0), "Clean");
        a.sync(&mut cloud);
        cloud.0[0].content = serde_json::json!({"version": 9});
        cloud.0[0].rev = 2;
        a.save((0, 0), "Edited");
        assert_eq!(a.sync_some(&mut cloud, usize::MAX), 1);
        assert_eq!((cloud.0[0].rev, a.names()), (2, vec![((0, 0), "Edited")]));
    }
}

//! Pointing a change at the id Director really gave an item added earlier in the same batch.
//!
//! A batch is predicted against a model that numbers new items one after another, but Director
//! also numbers the proxies a new device brings, so a room added after a device gets a later
//! id than predicted. The approval runner maps each predicted id to the real one as items are
//! created and calls [`Op::retarget_items`] on every change just before sending it.
//!
//! What it is not: a rewrite of programming, agent or binding ids. Only the fields that name
//! a project item a batch can create (a location, room or device) are retargeted.

use std::collections::HashMap;

use crate::Op;

impl Op {
    /// Whether this change creates a project item whose id later changes in a batch may name.
    pub fn creates_item(&self) -> bool {
        matches!(self, Op::AddDevice { .. } | Op::AddRoom { .. } | Op::AddLocation { .. } | Op::AddAgent { .. })
    }

    /// Replace every item id this change names that is a key of `map` (predicted id → real id).
    /// Predicted ids are all above the project's existing ones, so an existing item is never
    /// mistaken for a new one.
    pub fn retarget_items(&mut self, map: &HashMap<u32, u32>) {
        if map.is_empty() {
            return;
        }
        let fix = |id: &mut u32| {
            if let Some(real) = map.get(id) {
                *id = *real;
            }
        };
        match self {
            Op::AddDevice { room, .. } => fix(room),
            Op::AddRoom { floor, .. } => fix(floor),
            Op::AddLocation { parent, .. } => fix(parent),
            Op::RemoveItem { id } | Op::RenameItem { id, .. } => fix(id),
            Op::MoveItem { id, parent, before } => {
                fix(id);
                fix(parent);
                if let Some(b) = before {
                    fix(b);
                }
            }
            Op::AddConnection { consumer_device, provider_device, .. } => {
                fix(consumer_device);
                fix(provider_device);
            }
            Op::AddNetworkBinding { device, .. } | Op::SetProperty { device, .. } => fix(device),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LocationKind;

    #[test]
    fn later_changes_follow_the_real_ids() {
        let map = HashMap::from([(41, 44), (42, 45)]);
        let mut room = Op::AddRoom { floor: 41, name: "Den".into() };
        room.retarget_items(&map);
        assert_eq!(room, Op::AddRoom { floor: 44, name: "Den".into() });
        let mut dev = Op::AddDevice { room: 42, name: "TV".into(), driver: "tv.c4i".into() };
        dev.retarget_items(&map);
        assert_eq!(dev, Op::AddDevice { room: 45, name: "TV".into(), driver: "tv.c4i".into() });
        // An existing item keeps its id.
        let mut old = Op::AddDevice { room: 7, name: "TV".into(), driver: "tv.c4i".into() };
        old.retarget_items(&map);
        assert_eq!(old, Op::AddDevice { room: 7, name: "TV".into(), driver: "tv.c4i".into() });
        let mut loc = Op::AddLocation { parent: 41, kind: LocationKind::Floor, name: "Main".into() };
        loc.retarget_items(&map);
        assert!(matches!(loc, Op::AddLocation { parent: 44, .. }));
    }

    #[test]
    fn creators_are_the_add_changes() {
        assert!(Op::AddRoom { floor: 1, name: "x".into() }.creates_item());
        assert!(!Op::RenameItem { id: 1, name: "x".into() }.creates_item());
    }
}

//! Pointing a change at the id Director really gave an item added earlier in the same batch.
//!
//! A batch is predicted against a model that numbers new items one after another, but Director
//! also numbers the proxies a new device brings, so a room added after a device gets a later
//! id than predicted. The approval runner maps each predicted id to the real one as items are
//! created and calls [`Op::retarget_items`] on every change just before sending it.
//!
//! Only fields that name project items are retargeted. Programming line, event and binding
//! ids have their own namespaces, even when their numbers happen to match an item id.

use std::collections::HashMap;

use crate::{Op, program::{Condition, LineSpec}};

// Copies contain the lines as they looked at prediction time, including edits
// to targets inside an If and the AND/OR tests that belong to it.
fn retarget_lines(lines: &mut [c4_project::CodeItem], fix: &impl Fn(&mut u32)) {
    for line in lines {
        fix(&mut line.device);
        retarget_lines(&mut line.expression, fix);
        retarget_lines(&mut line.children, fix);
    }
}

impl Op {
    /// Whether this change creates a project item whose id later changes in a batch may name.
    pub fn creates_item(&self) -> bool {
        matches!(self, Op::AddDevice { .. } | Op::AddRoom { .. } | Op::AddLocation { .. } | Op::AddAgent { .. } | Op::AddDriverAgent { .. })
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
            Op::RemoveConnection { consumer_device, .. } => fix(consumer_device),
            Op::AddNetworkBinding { device, .. } | Op::RemoveNetworkBinding { device, .. }
            | Op::RepairNetworkBinding { device, .. } | Op::SetProperty { device, .. }
            | Op::RunAction { device, .. } | Op::SendCommand { device, .. } => fix(device),
            Op::SetRoomVisibility { room, device, .. } => {
                fix(room);
                fix(device);
            }
            Op::SetRoomMenuOrder { room, devices, hidden, .. } => {
                fix(room);
                for device in devices.iter_mut().chain(hidden) {
                    fix(device);
                }
            }
            Op::SetDiagnosticsIgnored { devices, .. } => devices.iter_mut().for_each(fix),
            Op::AddCode { device, target, .. }
            | Op::EditCode { device, line: LineSpec::AddCode { target, .. }, .. }
            | Op::AddConditional { device, condition: Condition::Device { target, .. }, .. }
            | Op::AddConditionPart { device, condition: Condition::Device { target, .. }, .. }
            | Op::EditCode { device, line: LineSpec::AddConditional { condition: Condition::Device { target, .. }, .. }, .. } => {
                fix(device);
                fix(target);
            }
            Op::CopyCode { device, from_device, lines, .. } => {
                fix(device);
                fix(from_device);
                retarget_lines(lines, &fix);
            }
            Op::AddControl { device, .. } | Op::AddElse { device, .. }
            | Op::AddConditional { device, .. } | Op::AddVariableCommand { device, .. }
            | Op::EditCode { device, .. } | Op::RemoveCode { device, .. }
            | Op::SetCodeEnabled { device, .. } | Op::MoveCode { device, .. }
            | Op::AddConditionPart { device, .. } | Op::RemoveConditionPart { device, .. } => fix(device),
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
    fn commands_and_programming_follow_the_confirmed_agent_id_once() {
        // An earlier device's proxy took 42. Director assigned 43 to the agent.
        let map = HashMap::from([(42, 43), (43, 45)]);
        let mut ignored = Op::SetDiagnosticsIgnored { devices: vec![42, 43], variable: Some(42) };
        ignored.retarget_items(&map);
        let xml = ignored.calls(None)[0].encode(false);
        assert!(xml.contains(r#"<param name="idvariable" type="number">42</param>"#));
        assert!(xml.contains("[43,45]"));
        let mut unbind = Op::RemoveNetworkBinding { device: 42, binding: 43 };
        unbind.retarget_items(&map);
        assert_eq!(unbind, Op::RemoveNetworkBinding { device: 43, binding: 43 });
        let mut unlink = Op::RemoveConnection { consumer_device: 42, consumer_binding: 43, class: "AUDIO".into() };
        unlink.retarget_items(&map);
        assert!(matches!(unlink, Op::RemoveConnection { consumer_device: 43, consumer_binding: 43, .. }));
        let mut send = Op::SendCommand { device: 42, command: "CHECK".into(), params: vec![] };
        send.retarget_items(&map);
        assert!(matches!(send, Op::SendCommand { device: 43, .. }));
        let mut line = Op::AddCode {
            device: 42, event: 42, target: 43, parent: 42, before: 43,
            command: "CHECK".into(), display: "Check NAME".into(), params: vec![],
        };
        line.retarget_items(&map);
        assert!(matches!(line, Op::AddCode { device: 43, target: 45, event: 42, parent: 42, before: 43, .. }));
        let mut delay = Op::AddControl {
            device: 42, event: 42, parent: 0, before: 0, control: crate::program::Control::Delay { ms: 1000 },
        };
        delay.retarget_items(&map);
        for op in [delay, line] {
            let xml = op.calls(None)[0].encode(false);
            assert!(xml.contains(r#"<param name="iddevice" type="number">43</param>"#));
            assert!(xml.contains(r#"<param name="idevent" type="number">42</param>"#));
        }
        let mut edit = Op::EditCode {
            device: 7, event: 42, id: 42,
            line: LineSpec::AddCode { target: 42, command: "CHECK".into(), display: "Check NAME".into(), params: vec![] },
        };
        edit.retarget_items(&map);
        let xml = edit.calls(None)[0].encode(false);
        assert!(xml.contains(r#"<param name="idcodeitemdevice" type="number">43</param>"#));
        assert!(xml.contains(r#"<param name="idcodeitem" type="number">42</param>"#));
    }

    #[test]
    fn creators_are_the_add_changes() {
        assert!(Op::AddRoom { floor: 1, name: "x".into() }.creates_item());
        assert!(!Op::RenameItem { id: 1, name: "x".into() }.creates_item());
    }
}

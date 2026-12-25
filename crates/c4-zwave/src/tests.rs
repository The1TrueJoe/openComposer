use super::*;

const STATUS: &str = r#"<c4soap async="1" name="OnDataToUI" result="0"><param name="iddevice" type="ulong">100123</param><param name="data" type="xml"><zwave><command>GET_CONTROLLER_STATUS</command><result>success</result><role>response</role><controllers><controller><deviceid>30</deviceid><status>secureS2</status><detail>noDetail</detail><selected>true</selected><module_uuid>zw:c0ffee01:01</module_uuid><suc_uuid>zw:c0ffee01:01</suc_uuid><role>suc|realPrimary</role><node_count>12</node_count></controller><controller><deviceid></deviceid><status>notReady</status></controller></controllers></zwave></param></c4soap>"#;

fn push(xml: &str) -> Push {
    parse_push(&format!("<zwave>{xml}</zwave>")).unwrap()
}

#[test]
fn reads_controller_status_and_skips_blank_entries() {
    let p = parse_push(STATUS).unwrap();
    assert_eq!(
        (p.command.as_str(), p.result.as_str(), p.role.as_str()),
        ("GET_CONTROLLER_STATUS", "success", "response")
    );
    let cs = p.controllers.unwrap();
    assert_eq!(cs.len(), 1);
    let c = &cs[0];
    assert_eq!(
        (c.device, c.selected, c.node_count, c.s2()),
        (30, true, 12, true)
    );
    assert_eq!(c.roles, ["suc", "realPrimary"]);
    assert_eq!(c.home_id().as_deref(), Some("c0ffee01"));
    assert_eq!(ready(&cs).unwrap().device, 30);
}

#[test]
fn composer_needs_a_selected_secure_primary_controller() {
    let c = Controller {
        device: 30,
        status: "secure".into(),
        selected: true,
        ..Default::default()
    };
    assert!(ready(std::slice::from_ref(&c)).is_ok());
    let off = Controller {
        selected: false,
        ..c.clone()
    };
    assert!(ready(&[off]).unwrap_err().contains("selected and secure"));
    let not_ready = Controller {
        status: "notReady".into(),
        ..c.clone()
    };
    assert!(ready(&[not_ready]).is_err());
    let secondary = Controller {
        roles: vec!["secondary".into()],
        ..c
    };
    assert!(ready(&[secondary]).unwrap_err().contains("secondary"));
    assert!(ready(&[]).is_err());
}

#[test]
fn calls_match_what_composer_sends() {
    let add = ZwaveAction::AddToMesh {
        operation: Mode::Enter,
    }
    .call(100123)
    .encode(false);
    assert!(add.contains(r#"name="SendToDeviceAsync""#), "{add}");
    assert!(
        add.contains(r#"<param name="iddevice" type="number">100123</param>"#),
        "{add}"
    );
    assert!(
        add.contains("<command>ADD_TO_MESH</command>") && add.contains("<static>enter</static>"),
        "{add}"
    );

    let abort = ZwaveAction::RemoveFromMesh {
        operation: Mode::Abort,
    }
    .call(1)
    .encode(false);
    assert!(
        abort.contains("<command>REMOVE_FROM_MESH</command>")
            && abort.contains("<static>abort</static>"),
        "{abort}"
    );

    let failed = ZwaveAction::RemoveFailed {
        node: "zw:c0ffee01:1a".into(),
    }
    .call(1)
    .encode(false);
    assert!(
        failed.contains("<name>operation</name>") && failed.contains("<static>enter</static>"),
        "{failed}"
    );
    assert!(
        failed.contains("<name>uuid</name>") && failed.contains("<static>zw:c0ffee01:1a</static>"),
        "{failed}"
    );

    let nvm = ZwaveAction::AuthorizeNvm { restore: false }
        .call(1)
        .encode(false);
    assert!(
        nvm.contains("<command>MANAGE_NVM</command>")
            && nvm.contains("<static>authorize</static>")
            && nvm.contains("<static>failure</static>"),
        "{nvm}"
    );
    let save = ZwaveAction::ManageNvm {
        operation: Nvm::Save,
    }
    .call(1)
    .encode(false);
    assert!(save.contains("<static>save</static>"), "{save}");
}

#[test]
fn the_s2_pin_goes_to_the_controller_and_nowhere_else() {
    let a = ZwaveAction::AddDsk {
        pin: "12345".into(),
        remainder: "23456-34567-45678".into(),
    };
    a.validate().unwrap();
    let call = a.call(1).encode(false);
    assert!(
        call.contains(r#"<value type="password"><static>12345-23456-34567-45678</static>"#),
        "{call}"
    );
    let shown = serde_json::to_string(&a).unwrap();
    assert!(!shown.contains("12345"), "{shown}");
    assert!(!a.describe().contains("12345"));
    // A masked PIN that comes back is refused, never sent.
    let back: ZwaveAction = serde_json::from_str(&shown).unwrap();
    assert!(back.validate().is_err());
}

#[test]
fn bad_pins_and_node_addresses_are_refused() {
    let dsk = |pin: &str, rest: &str| {
        ZwaveAction::AddDsk {
            pin: pin.into(),
            remainder: rest.into(),
        }
        .validate()
    };
    assert!(dsk("1234", "-23456").is_err());
    assert!(dsk("1234a", "-23456").is_err());
    assert!(dsk("12345", "-23456--1").is_err());
    assert!(dsk("12345", "-23456-34567").is_ok());
    assert!(
        ZwaveAction::NeighborUpdate {
            node: "garbage".into()
        }
        .validate()
        .is_err()
    );
    assert!(
        ZwaveAction::NeighborUpdate {
            node: "zw:c0ffee01:1A".into()
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn only_mesh_changes_need_a_ready_controller() {
    assert!(
        ZwaveAction::AddToMesh {
            operation: Mode::Enter
        }
        .needs_ready_controller()
    );
    assert!(
        !ZwaveAction::AddToMesh {
            operation: Mode::Abort
        }
        .needs_ready_controller()
    );
    assert!(
        ZwaveAction::NeighborUpdate {
            node: "zw:1:2".into()
        }
        .needs_ready_controller()
    );
    assert!(
        !ZwaveAction::ManageNvm {
            operation: Nvm::Save
        }
        .needs_ready_controller()
    );
}

#[test]
fn node_addresses_read_as_composer_shows_them() {
    let a = NodeAddress::parse("zw:C0FFEE01:1A").unwrap();
    assert_eq!(
        (a.home.as_str(), a.label()),
        ("c0ffee01", "0x1a".to_string())
    );
    assert!(NodeAddress::parse("zw:c0ffee01").is_none());
    assert!(NodeAddress::parse("zw:c0ffee01:1a:2").is_none());
}

#[test]
fn explains_the_add_sequence() {
    let open = push(
        "<command>AddRemoveNodeMsg</command><result>success</result><actor>agent</actor><operation>add</operation><timeout>60</timeout><abort>false</abort><uuid/>",
    );
    assert!(explain(&open).unwrap().contains("for 60 s"));
    let dsk = push(
        "<command>AddRemoveNodeMsg</command><result>success</result><operation>input_dsk</operation><uuid>zw:c0ffee01:1a</uuid><display_dsk>xxxxx-23456-34567</display_dsk>",
    );
    assert!(explain(&dsk).unwrap().contains("-23456-34567"));
    assert_eq!(dsk_remainder(dsk.field("display_dsk")), "-23456-34567");
    let joined = push(
        "<command>AddRemoveNodeMsg</command><result>success</result><operation>add</operation><uuid>zw:c0ffee01:1a</uuid>",
    );
    assert!(explain(&joined).unwrap().contains("0x1a joined"));
    let s0 = push(
        "<command>ConfigurationMsg</command><result>success</result><operation>finish</operation><uuid>zw:c0ffee01:1a</uuid><security_status>Z-Wave S0</security_status>",
    );
    assert!(explain(&s0).unwrap().contains("S0"));
    let busy = push("<command>ADD_TO_MESH</command><result>busy</result>");
    assert!(explain(&busy).unwrap().contains("busy"));
    let fine = push("<command>ADD_TO_MESH</command><result>success</result><role>response</role>");
    assert!(explain(&fine).is_none());
    let cancelled = push(
        "<command>AddRemoveNodeMsg</command><result>success</result><actor>daemon</actor><operation>add</operation><abort>true</abort>",
    );
    assert_eq!(explain(&cancelled).unwrap(), "Cancelled.");
}

#[test]
fn explains_remove_failed_and_memory() {
    let nf = push(
        "<command>REMOVE_FAILED</command><result>failure</result><status>nodeNotFailed</status>",
    );
    assert!(explain(&nf).unwrap().contains("isn't in a failed state"));
    let other = push("<command>REMOVE_FAILED</command><result>failure</result>");
    assert_eq!(
        explain(&other).unwrap(),
        "The failed node wasn't removed (failure)."
    );
    let ask = push(
        "<command>ManageNvmMsg</command><result>success</result><actor>agent</actor><operation>authorize</operation><percent_complete>0</percent_complete>",
    );
    assert!(explain(&ask).unwrap().contains("Restore it?"));
    let none = push(
        "<command>ManageNvmMsg</command><result>nosuchfile</result><operation>restore</operation>",
    );
    assert!(explain(&none).unwrap().contains("no saved"));
}

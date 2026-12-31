//! The reader on whole PDFs: synthetic proposals written by `fixtures/make_fixtures.py`, one
//! per layout (rooms in a column, room heading rows across two pages, "Room: item" lines).

use c4_proposal::model::{Item, Kind, Link, Plan};

fn draft(name: &str) -> Plan {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    c4_proposal::draft(&bytes, name).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn rooms(p: &Plan) -> Vec<&str> {
    p.rooms.iter().map(|r| r.name.as_str()).collect()
}

fn by_model<'a>(p: &'a Plan, model: &str) -> &'a Item {
    p.rooms.iter().flat_map(|r| &r.items).find(|i| i.model == model).unwrap_or_else(|| panic!("no {model} in {p:#?}"))
}

fn linked(p: &Plan, from: &str, to: &str) -> bool {
    let (f, t) = (by_model(p, from).id.clone(), by_model(p, to).id.clone());
    p.connections.iter().any(|c| c.from == f && c.to.as_deref() == Some(t.as_str()) && !c.accepted)
}

#[test]
fn a_table_with_rooms_in_a_column() {
    let p = draft("rooms-in-column.pdf");
    assert_eq!(p.read_by, "tables");
    assert_eq!(rooms(&p), ["Living Room", "Kitchen", "Equipment Rack"], "{p:#?}");
    assert_eq!(p.rooms.iter().map(|r| r.items.len()).collect::<Vec<_>>(), [5, 2, 5], "{p:#?}");

    let tv = by_model(&p, "XBR-65X900H");
    assert_eq!((tv.manufacturer.as_str(), tv.kind, tv.quantity, tv.skip), ("Sony", Kind::Tv, 1, false));
    let keypad = by_model(&p, "C4-KD120");
    assert_eq!((keypad.kind, keypad.quantity, keypad.buttons), (Kind::Keypad, 2, Some(6)));
    assert_eq!(keypad.name, "6-button keypad");
    assert_eq!(by_model(&p, "A2843").kind, Kind::VideoSource);
    assert_eq!(by_model(&p, "AVR-X3800H").kind, Kind::Receiver);
    assert_eq!(by_model(&p, "TS-PAMP8-100").kind, Kind::Amplifier);
    assert_eq!(by_model(&p, "S23").kind, Kind::AudioSource);
    // Speakers, the controller and labour aren't added.
    let speakers = by_model(&p, "TS-ICS-6");
    assert_eq!((speakers.kind, speakers.quantity, speakers.skip), (Kind::Speaker, 2, true));
    assert!(by_model(&p, "C4-CORE5").skip);
    let labour = p.rooms[2].items.last().unwrap();
    assert_eq!((labour.kind, labour.skip), (Kind::Passive, true));

    assert!(linked(&p, "A2843", "AVR-X3800H"), "{:#?}", p.connections);
    assert!(linked(&p, "AVR-X3800H", "XBR-65X900H"));
    assert!(linked(&p, "S23", "TS-PAMP8-100"));
    // The kitchen has speakers and nothing to drive them: the amplifier's first output.
    let zone = p.connections.iter().find(|c| c.kind == Link::Zone).expect("a zone");
    assert_eq!((zone.room.as_deref(), zone.output), (Some("Kitchen"), Some(1)));
    assert_eq!(p.connections.len(), 4, "{:#?}", p.connections);
}

#[test]
fn heading_rows_wrapped_lines_and_a_second_page() {
    let p = draft("room-headings.pdf");
    assert_eq!(p.read_by, "tables");
    assert_eq!(rooms(&p), ["Theater", "Primary Bedroom", "Patio", "Front Door"], "{p:#?}");
    let keypad = by_model(&p, "C4-KCB");
    assert_eq!((keypad.kind, keypad.quantity, keypad.buttons), (Kind::Keypad, 2, Some(2)));
    assert!(keypad.description.ends_with("includes faceplate and color kit"), "{}", keypad.description);
    assert_eq!(by_model(&p, "LS12000").kind, Kind::Projector);
    assert_eq!(by_model(&p, "STRATO-V").kind, Kind::VideoSource);
    assert_eq!(by_model(&p, "RRD-6CL").kind, Kind::Lighting);
    assert_eq!(by_model(&p, "DBP2-X1").kind, Kind::Doorbell);
    let patio = by_model(&p, "PS-S63T");
    assert_eq!((patio.quantity, patio.skip, patio.page), (2, true, 2));
    assert!(linked(&p, "STRATO-V", "AVR-A1H"));
    assert!(linked(&p, "AVR-A1H", "LS12000"));
    assert!(linked(&p, "3820R", "OLED55C3PUA"));
    assert_eq!(p.connections.len(), 3, "{:#?}", p.connections);
}

#[test]
fn room_lines_and_bullets() {
    let p = draft("room-lines.pdf");
    assert_eq!(p.read_by, "lines");
    assert_eq!(rooms(&p), ["Living Room", "Kitchen", "Office"], "{p:#?}");
    let living: Vec<Kind> = p.rooms[0].items.iter().map(|i| i.kind).collect();
    assert_eq!(living, [Kind::Tv, Kind::VideoSource, Kind::Soundbar]);
    let keypad = by_model(&p, "C4-KD120");
    assert_eq!((keypad.manufacturer.as_str(), keypad.quantity, keypad.buttons), ("Control4", 2, Some(6)));
    assert_eq!(by_model(&p, "RRD-6CL").quantity, 3);
    assert_eq!(by_model(&p, "EB-STATE6-01").kind, Kind::Thermostat);
    assert_eq!(by_model(&p, "C4-T5IW8").kind, Kind::Touchscreen);
    let office = &p.rooms[2].items;
    assert_eq!(office.len(), 2, "the warranty note isn't an item: {office:#?}");
    assert_eq!((office[1].kind, office[1].skip), (Kind::Speaker, true));
    let tv = by_model(&p, "QN65Q80C").id.clone();
    let apple = p.rooms[0].items[1].id.clone();
    let bar = p.rooms[0].items[2].id.clone();
    assert!(p.connections.iter().any(|c| c.from == apple && c.to.as_deref() == Some(tv.as_str())));
    assert!(p.connections.iter().any(|c| c.from == tv && c.to.as_deref() == Some(bar.as_str()) && c.kind == Link::Audio));
}

#[test]
fn an_edited_plan_survives_json() {
    let mut p = draft("rooms-in-column.pdf");
    p.rooms[0].items[0].name = "Family TV".into();
    p.connections[0].accepted = true;
    let back: Plan = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(back, p);
}

#[test]
fn the_text_keeps_columns_apart() {
    let path = format!("{}/tests/fixtures/rooms-in-column.pdf", env!("CARGO_MANIFEST_DIR"));
    let t = c4_proposal::text(&std::fs::read(path).unwrap()).unwrap();
    assert!(t.starts_with("--- page 1 ---\n"), "{t}");
    assert!(t.contains("Living Room | Sony | XBR-65X900H"), "{t}");
}

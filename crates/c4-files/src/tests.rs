use super::*;

#[test]
fn paths_are_tidied_and_dotdot_refused() {
    assert_eq!(normalize("/etc//hosts/").unwrap(), "/etc/hosts");
    assert_eq!(normalize(" /./tmp/x ").unwrap(), "/tmp/x");
    assert_eq!(normalize("/").unwrap(), "/");
    assert!(normalize("etc/hosts").is_err());
    assert!(normalize("/tmp/../dev/mtd0").is_err());
    assert!(normalize("/tmp/a\nb").is_err());
    assert_eq!(parent("/etc/hosts"), "/etc");
    assert_eq!(parent("/etc"), "/");
    assert_eq!(base("/etc/hosts"), "hosts");
    assert_eq!(join("/", "etc"), "/etc");
}

#[test]
fn dangerous_paths_are_refused_with_a_reason() {
    for p in [
        "/",
        "/dev/mtd0",
        "/dev",
        "/proc/sys/kernel",
        "/sys/class",
        "/boot/vmlinuz",
        "/etc/.ssh/authorized_keys",
        "/mnt/internal/net/x",
    ] {
        assert!(write_refusal(p).is_some(), "{p}");
    }
    for p in ["/tmp/oc/x", "/etc/hosts", "/control4/etc/x", "/devices", "/mnt/internal/images/a.jpg"] {
        assert!(write_refusal(p).is_none(), "{p}");
    }
    assert!(removal_refusal("/etc").is_some());
    assert!(removal_refusal("/tmp/x").is_none());
}

#[test]
fn quoting_survives_quotes() {
    assert_eq!(quote("/tmp/it's"), r"'/tmp/it'\''s'");
}

#[test]
fn a_busybox_listing_parses() {
    let out = "E\t81a4\t173\t1798237621\troot\troot\t/etc/hosts\n\
               E\t41ed\t4096\t1784953079\troot\troot\t/etc/zwaved\n\
               E\ta1ff\t20\t1700000000\troot\troot\t/etc/images\n\
               L\t41ed\t/mnt/internal/images\t/etc/images\n\
               garbage\n";
    let l = parse_list("/etc", out);
    let names: Vec<&str> = l.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["images", "zwaved", "hosts"]);
    let hosts = &l.entries[2];
    assert_eq!(hosts.kind, Kind::File);
    assert_eq!(hosts.mode, "rw-r--r--");
    assert_eq!(hosts.path, "/etc/hosts");
    assert_eq!(hosts.size, 173);
    let link = &l.entries[0];
    assert_eq!(link.kind, Kind::Link);
    assert_eq!(link.target.as_deref(), Some("/mnt/internal/images"));
    assert_eq!(link.target_kind, Some(Kind::Folder));
    assert!(l.truncated_from.is_none());
}

#[test]
fn binary_is_told_from_text() {
    assert!(!looks_binary(b"hello\n", false));
    assert!(looks_binary(b"he\0llo", false));
    assert!(looks_binary(&[0xff, 0xfe, b'a'], false));
    // A character cut off by a partial read is still text.
    let s = "caf\u{e9}".as_bytes();
    assert!(!looks_binary(&s[..s.len() - 1], true));
    let r = parse_read("/a", b"5\nhello!", 5).unwrap();
    assert_eq!(r.text.as_deref(), Some("hello"));
    assert!(r.truncated);
    assert_eq!(r.size, 5);
}

#[test]
fn undo_puts_back_what_was_kept() {
    let kept = Kept::File {
        copy: "/keep/1-x".into(),
        size: 3,
    };
    let w = FileChange::Write {
        path: "/tmp/x".into(),
        text: Some("new".into()),
        bytes: vec![],
        from: None,
        kept: Some(kept.clone()),
    };
    assert_eq!(
        w.undo().unwrap(),
        FileChange::Restore {
            path: "/tmp/x".into(),
            copy: kept.clone(),
            kept: None
        }
    );
    let new = FileChange::Write {
        path: "/tmp/y".into(),
        text: Some("n".into()),
        bytes: vec![],
        from: None,
        kept: Some(Kept::Nothing),
    };
    assert_eq!(
        new.undo().unwrap(),
        FileChange::Delete {
            path: "/tmp/y".into(),
            kept: None
        }
    );
    let d = FileChange::Delete {
        path: "/tmp/x".into(),
        kept: Some(kept.clone()),
    };
    assert!(matches!(d.undo().unwrap(), FileChange::Restore { .. }));
    let r = FileChange::Rename {
        from: "/tmp/a".into(),
        to: "/tmp/b".into(),
    };
    assert_eq!(
        r.undo().unwrap(),
        FileChange::Rename {
            from: "/tmp/b".into(),
            to: "/tmp/a".into()
        }
    );
    // Not applied yet: nothing kept, nothing to undo with.
    assert!(
        FileChange::Delete {
            path: "/tmp/x".into(),
            kept: None
        }
        .undo()
        .is_err()
    );
}

#[test]
fn checks_refuse_before_anything_is_sent() {
    let mut c = FileChange::Delete {
        path: "/dev/mmcblk0".into(),
        kept: None,
    };
    assert!(c.check().is_err());
    let mut c = FileChange::Rename {
        from: "/tmp/a".into(),
        to: "/tmp/a/b".into(),
    };
    assert!(c.check().is_err());
    let mut c = FileChange::Write {
        path: "/tmp//x/".into(),
        text: Some("a".into()),
        bytes: vec![],
        from: None,
        kept: None,
    };
    c.check().unwrap();
    assert_eq!(c.paths(), ["/tmp/x"]);
}

#[test]
fn a_text_edit_diffs() {
    let d = unified_diff("a\nb\nc\n", "a\nB\nc\n", "/etc/x");
    assert!(d.contains("-b\n") && d.contains("+B\n"), "{d}");
    assert!(d.contains("a/etc/x"));
}

/// The commands run for real against a temporary folder, through `sh` on this machine. Linux
/// only: the listing uses `stat -c`, which BusyBox and GNU have and macOS's BSD stat doesn't.
#[cfg(target_os = "linux")]
mod live {
    use super::super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    struct Local;

    impl Runner for Local {
        fn run(&self, cmd: &str, stdin: Option<&[u8]>, max: usize) -> Result<Vec<u8>, String> {
            let mut child = Command::new("sh")
                .arg("-c")
                .arg(cmd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            {
                let mut input = child.stdin.take().unwrap();
                if let Some(b) = stdin {
                    input.write_all(b).map_err(|e| e.to_string())?;
                }
            }
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(format!("`{cmd}` failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            if out.stdout.len() > max {
                return Err(format!("sent more than {max} bytes"));
            }
            Ok(out.stdout)
        }
    }

    struct Dirs {
        root: std::path::PathBuf,
        keep: std::path::PathBuf,
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
            let _ = std::fs::remove_dir_all(&self.keep);
        }
    }

    fn dirs(name: &str) -> Dirs {
        let t = std::env::temp_dir();
        let root = t.join(format!("c4files-{name}-{}", std::process::id()));
        let keep = t.join(format!("c4files-keep-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&keep).unwrap();
        Dirs { root, keep }
    }

    fn p(d: &Dirs, rel: &str) -> String {
        format!("{}/{rel}", d.root.display())
    }

    #[test]
    fn list_read_and_fetch() {
        let d = dirs("list");
        std::fs::write(d.root.join("a.txt"), "hello\n").unwrap();
        std::fs::create_dir(d.root.join("sub")).unwrap();
        std::fs::write(d.root.join("sub/b.bin"), [0u8, 1, 2]).unwrap();
        std::os::unix::fs::symlink(d.root.join("sub"), d.root.join("to-sub")).unwrap();
        let l = list(&Local, &d.root.display().to_string()).unwrap();
        let names: Vec<&str> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "to-sub", "a.txt"]);
        assert_eq!(l.entries[1].target_kind, Some(Kind::Folder));
        assert_eq!(l.entries[2].size, 6);

        let t = read(&Local, &p(&d, "a.txt"), 1000).unwrap();
        assert_eq!(t.text.as_deref(), Some("hello\n"));
        assert!(!t.truncated);
        assert!(read(&Local, &p(&d, "sub/b.bin"), 1000).unwrap().binary);
        assert!(read(&Local, &p(&d, "sub"), 1000).is_err());

        let f = fetch(&Local, &p(&d, "a.txt")).unwrap();
        assert_eq!(f.bytes, b"hello\n");
        let f = fetch(&Local, &p(&d, "sub")).unwrap();
        assert!(f.folder && f.name == "sub.tar.gz" && f.bytes.starts_with(&[0x1f, 0x8b]));
    }

    #[test]
    fn write_edit_delete_and_undo() {
        let d = dirs("write");
        let keep = d.keep.clone();
        // A new file, then its undo removes it.
        let new = FileChange::Write {
            path: p(&d, "n.txt"),
            text: Some("one\n".into()),
            bytes: vec![],
            from: None,
            kept: None,
        };
        let (applied, _) = apply(&Local, &new, &keep).unwrap();
        assert_eq!(std::fs::read_to_string(d.root.join("n.txt")).unwrap(), "one\n");
        let pv = preview(
            &Local,
            &FileChange::Write {
                path: p(&d, "n.txt"),
                text: Some("two\n".into()),
                bytes: vec![],
                from: None,
                kept: None,
            },
        )
        .unwrap();
        assert!(pv.diff.unwrap().contains("+two"));
        apply(&Local, &applied.undo().unwrap(), &keep).unwrap();
        assert!(!d.root.join("n.txt").exists());

        // An edit keeps the old file and its mode; undo puts the old text back.
        std::fs::write(d.root.join("e.conf"), "old\n").unwrap();
        std::fs::set_permissions(d.root.join("e.conf"), std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
        let edit = FileChange::Write {
            path: p(&d, "e.conf"),
            text: Some("new\n".into()),
            bytes: vec![],
            from: None,
            kept: None,
        };
        let (applied, _) = apply(&Local, &edit, &keep).unwrap();
        assert_eq!(std::fs::read_to_string(d.root.join("e.conf")).unwrap(), "new\n");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(d.root.join("e.conf")).unwrap().permissions().mode() & 0o777, 0o600);
        let (undone, _) = apply(&Local, &applied.undo().unwrap(), &keep).unwrap();
        assert_eq!(std::fs::read_to_string(d.root.join("e.conf")).unwrap(), "old\n");
        // Undoing the undo is an edit again.
        apply(&Local, &undone.undo().unwrap(), &keep).unwrap();
        assert_eq!(std::fs::read_to_string(d.root.join("e.conf")).unwrap(), "new\n");

        // A deleted folder comes back whole.
        std::fs::create_dir_all(d.root.join("f/g")).unwrap();
        std::fs::write(d.root.join("f/g/x"), "x").unwrap();
        let (gone, _) = apply(&Local, &FileChange::Delete { path: p(&d, "f"), kept: None }, &keep).unwrap();
        assert!(!d.root.join("f").exists());
        apply(&Local, &gone.undo().unwrap(), &keep).unwrap();
        assert_eq!(std::fs::read_to_string(d.root.join("f/g/x")).unwrap(), "x");

        // A deleted link is a link again.
        std::os::unix::fs::symlink("e.conf", d.root.join("l")).unwrap();
        let (gone, _) = apply(&Local, &FileChange::Delete { path: p(&d, "l"), kept: None }, &keep).unwrap();
        apply(&Local, &gone.undo().unwrap(), &keep).unwrap();
        assert_eq!(std::fs::read_link(d.root.join("l")).unwrap().to_str(), Some("e.conf"));
    }

    #[test]
    fn rename_and_folders() {
        let d = dirs("rename");
        let keep = d.keep.clone();
        let (made, _) = apply(&Local, &FileChange::NewFolder { path: p(&d, "nf") }, &keep).unwrap();
        assert!(d.root.join("nf").is_dir());
        std::fs::write(d.root.join("a"), "a").unwrap();
        std::fs::write(d.root.join("b"), "b").unwrap();
        // Never over something already there.
        assert!(
            apply(
                &Local,
                &FileChange::Rename {
                    from: p(&d, "a"),
                    to: p(&d, "b")
                },
                &keep
            )
            .is_err()
        );
        let (r, _) = apply(
            &Local,
            &FileChange::Rename {
                from: p(&d, "a"),
                to: p(&d, "nf/a"),
            },
            &keep,
        )
        .unwrap();
        assert!(d.root.join("nf/a").exists());
        apply(&Local, &r.undo().unwrap(), &keep).unwrap();
        assert!(d.root.join("a").exists());
        apply(&Local, &made.undo().unwrap(), &keep).unwrap();
        assert!(!d.root.join("nf").exists());
    }

    #[test]
    fn links_cant_carry_a_change_into_a_refused_place() {
        let d = dirs("links");
        let keep = d.keep.clone();
        std::os::unix::fs::symlink("/dev", d.root.join("devlink")).unwrap();
        let e = apply(
            &Local,
            &FileChange::Write {
                path: p(&d, "devlink/null"),
                text: Some("x".into()),
                bytes: vec![],
                from: None,
                kept: None,
            },
            &keep,
        )
        .unwrap_err();
        assert!(e.contains("/dev"), "{e}");
        std::os::unix::fs::symlink("/etc/passwd", d.root.join("hn")).unwrap();
        let e = apply(
            &Local,
            &FileChange::Write {
                path: p(&d, "hn"),
                text: Some("x".into()),
                bytes: vec![],
                from: None,
                kept: None,
            },
            &keep,
        )
        .unwrap_err();
        assert!(e.contains("link"), "{e}");
        // Put back only openComposer's own copies.
        std::fs::write(d.root.join("elsewhere"), "x").unwrap();
        let e = apply(
            &Local,
            &FileChange::Restore {
                path: p(&d, "r"),
                copy: Kept::File {
                    copy: p(&d, "elsewhere"),
                    size: 1,
                },
                kept: None,
            },
            &keep,
        )
        .unwrap_err();
        assert!(e.contains("own copies"), "{e}");
    }
}

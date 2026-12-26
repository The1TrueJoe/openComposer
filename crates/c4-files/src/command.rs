//! One-off shell commands on a controller: which are plainly read-only (and may run without an
//! approval card), which are refused outright (anything aimed at the flash, eMMC or bootloader),
//! and how a command is wrapped to run in a folder.
//!
//! The read-only test is deliberately narrow: a command passes only when every part of a plain
//! pipeline starts with a known reader and the line has no redirection, substitution, `;`, `&`
//! or other shell syntax that could hide a write. Anything else simply asks first.

/// Programs that only read, whatever their arguments (within the checks in [`read_only`]).
const READERS: &[&str] = &[
    "ls",
    "cat",
    "head",
    "tail",
    "grep",
    "egrep",
    "fgrep",
    "ps",
    "df",
    "free",
    "uptime",
    "uname",
    "du",
    "stat",
    "wc",
    "id",
    "whoami",
    "hostname",
    "date",
    "pwd",
    "echo",
    "printf",
    "which",
    "readlink",
    "realpath",
    "basename",
    "dirname",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "netstat",
    "lsof",
    "pidof",
    "pgrep",
    "dmesg",
    "printenv",
    "mount",
    "lsmod",
    "sort",
    "cut",
    "tr",
    "file",
    "strings",
    "hexdump",
    "xxd",
    "od",
    "top",
    "pstree",
    "find",
    "ip",
    "ifconfig",
];

/// Arguments that make `find` write or run something.
const FIND_ACTIONS: &[&str] = &["-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls"];

/// `ip` objects that are read when shown.
const IP_OBJECTS: &[&str] = &[
    "a",
    "addr",
    "address",
    "r",
    "route",
    "l",
    "link",
    "n",
    "neigh",
    "neighbour",
    "-4",
    "-6",
    "-s",
    "-br",
];

/// Whether `cmd` is plainly read-only: a pipeline of known readers with no shell syntax that
/// could write (`>`, `;`, `&`, `$(…)`, backquotes, braces), `find` without its actions, `ip`
/// only listing, and `ifconfig` with at most an interface name. `date` and `hostname` only
/// without arguments (with one they set the clock or the name); `top` only in batch mode.
pub fn read_only(cmd: &str) -> bool {
    let cmd = cmd.trim();
    if cmd.is_empty() || cmd.contains(['>', '<', ';', '&', '`', '$', '(', ')', '{', '}', '\n', '\r', '\\']) {
        return false;
    }
    cmd.split('|').all(|part| {
        let words: Vec<&str> = part.split_whitespace().collect();
        let Some(first) = words.first() else { return false };
        let args = &words[1..];
        if !READERS.contains(first) {
            return false;
        }
        match *first {
            "find" => !args.iter().any(|a| FIND_ACTIONS.contains(&a.trim_matches(|c| c == '\'' || c == '"'))),
            "ip" => args.iter().all(|a| IP_OBJECTS.contains(a) || *a == "show" || *a == "list" || *a == "ls"),
            "ifconfig" => args.len() <= 1 && args.iter().all(|a| !a.starts_with('-')),
            // With arguments these set the clock, the name, or mount something.
            "date" | "hostname" | "mount" => args.is_empty(),
            "top" => args.iter().any(|a| a.starts_with("-b")),
            // `-o` writes the sorted output to a file.
            "sort" => !args.iter().any(|a| a.starts_with("-o") || a.starts_with("--output")),
            // `-c`/`-C` clear the kernel log, `-n`/`-D`/`-E` change console logging.
            "dmesg" => !args.iter().any(|a| a.starts_with('-') && a.contains(['c', 'C', 'n', 'D', 'E'])),
            _ => true,
        }
    })
}

/// Device paths and programs that reach the flash, eMMC or bootloader.
const DEVICE_PATHS: &[&str] = &[
    "/dev/mtd",
    "/dev/mmcblk",
    "/dev/nand",
    "/dev/sd",
    "/dev/hd",
    "/dev/nvme",
    "/dev/ubi",
    "/dev/mem",
    "/dev/kmem",
    "/dev/port",
];
const FLASH_TOOLS: &[&str] = &[
    "flash_erase",
    "flash_eraseall",
    "flashcp",
    "nandwrite",
    "nanddump",
    "mtd_debug",
    "flash_lock",
    "flash_unlock",
    "ubiformat",
    "ubiattach",
    "fw_setenv",
    "mkfs",
    "mke2fs",
    "mkdosfs",
    "mkswap",
    "fdisk",
    "parted",
    "sfdisk",
    "wipefs",
    "blkdiscard",
    "mmc",
    "flashrom",
];

/// Why `cmd` is refused outright, if it is: it names a flash, eMMC or memory device or a tool
/// that writes one. `ls` of such a path is allowed (it only lists).
pub fn refusal(cmd: &str) -> Option<String> {
    let words: Vec<&str> = cmd
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '`' | '\'' | '"'))
        .filter(|w| !w.is_empty())
        .collect();
    if let Some(tool) = words
        .iter()
        .map(|w| w.rsplit('/').next().unwrap_or(w))
        .find(|w| FLASH_TOOLS.contains(w) || w.starts_with("mkfs."))
    {
        return Some(format!("“{tool}” writes the controller's flash or disks; openComposer won't run it"));
    }
    let only_lists = cmd.trim_start().starts_with("ls ") && read_only(cmd);
    if let Some(dev) = DEVICE_PATHS.iter().find(|d| cmd.contains(*d)) {
        if !only_lists {
            return Some(format!(
                "this command touches {dev}…, the controller's flash, eMMC or memory; openComposer won't run it (a mistake there can leave the controller unable to start)"
            ));
        }
    }
    None
}

/// `cmd` run in `cwd` (when given), as one `sh` line.
pub fn in_folder(cmd: &str, cwd: Option<&str>) -> String {
    match cwd {
        Some(d) => format!("cd -- {} && {{\n{cmd}\n}}", crate::quote(d)),
        None => cmd.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_pass_and_writers_ask() {
        for c in [
            "ls -la /",
            "uname -a",
            "uptime",
            "cat /etc/hosts | grep local",
            "find /etc -name '*.conf'",
            "ip addr",
            "ip route show",
            "ifconfig",
            "ifconfig eth0",
            "df -k",
            "ps",
            "date",
            "top -b -n 1",
        ] {
            assert!(read_only(c), "{c}");
        }
        for c in [
            "rm -rf /tmp/x",
            "echo hi > /tmp/x",
            "ls; reboot",
            "cat $(which reboot)",
            "find / -delete",
            "find /tmp -exec rm {} +",
            "ip link set eth0 down",
            "ifconfig eth0 down",
            "date -s 2020",
            "hostname evil",
            "top",
            "ls && reboot",
            "cat `ls`",
            "sed -i s/a/b/ /etc/x",
            "",
        ] {
            assert!(!read_only(c), "{c}");
        }
    }

    #[test]
    fn flash_and_devices_are_refused() {
        assert!(refusal("dd if=/tmp/x of=/dev/mmcblk0").is_some());
        assert!(refusal("cat /dev/mtd0 > /tmp/x").is_some());
        assert!(refusal("flash_erase /dev/mtd0 0 0").is_some());
        assert!(refusal("/usr/sbin/nandwrite -p /dev/mtd1 x").is_some());
        assert!(refusal("mkfs.ext4 /dev/sda1").is_some());
        assert!(refusal("ls -l /dev/mmcblk0p1").is_none());
        assert!(refusal("cat /proc/mtd").is_none());
        assert!(refusal("uname -a").is_none());
        assert!(refusal("echo hi > /tmp/oc/x").is_none());
    }

    #[test]
    fn a_folder_wraps_the_command() {
        assert_eq!(in_folder("ls", Some("/tmp/a b")), "cd -- '/tmp/a b' && {\nls\n}");
        assert_eq!(in_folder("ls", None), "ls");
    }
}

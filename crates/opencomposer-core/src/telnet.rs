//! Just enough telnet (RFC 854) for a terminal to a device that only offers it: answers option
//! requests, takes the server's echo and suppress-go-ahead, tells it the terminal's type and
//! size, and passes everything else through. Pure, so it is tested on byte strings.

use std::collections::HashSet;

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

const BINARY: u8 = 0;
const ECHO: u8 = 1;
const SGA: u8 = 3;
const TTYPE: u8 = 24;
const NAWS: u8 = 31;

/// Options we let the server turn on at its end.
const THEIRS: &[u8] = &[BINARY, ECHO, SGA];
/// Options we turn on at ours when asked.
const OURS: &[u8] = &[BINARY, SGA, TTYPE, NAWS];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Data,
    Iac,
    Opt(u8),
    Sub,
    SubIac,
}

#[derive(Debug)]
pub struct Telnet {
    state: State,
    sub: Vec<u8>,
    cols: u16,
    rows: u16,
    ours: HashSet<u8>,
    theirs: HashSet<u8>,
    /// Options already refused, so a repeated request isn't answered in a loop.
    refused: HashSet<(u8, u8)>,
}

impl Telnet {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self { state: State::Data, sub: vec![], cols, rows, ours: HashSet::new(), theirs: HashSet::new(), refused: HashSet::new() }
    }

    /// Bytes from the server: what to show, and what to answer.
    pub fn feed(&mut self, input: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let (mut show, mut reply) = (Vec::with_capacity(input.len()), vec![]);
        for &b in input {
            self.state = match (self.state, b) {
                (State::Data, IAC) => State::Iac,
                (State::Data, b) => {
                    show.push(b);
                    State::Data
                }
                (State::Iac, IAC) => {
                    show.push(IAC);
                    State::Data
                }
                (State::Iac, DO | DONT | WILL | WONT) => State::Opt(b),
                (State::Iac, SB) => {
                    self.sub.clear();
                    State::Sub
                }
                // NOP, go-ahead, data mark and the like carry nothing to show.
                (State::Iac, _) => State::Data,
                (State::Opt(cmd), opt) => {
                    self.option(cmd, opt, &mut reply);
                    State::Data
                }
                (State::Sub, IAC) => State::SubIac,
                (State::Sub, b) => {
                    self.sub.push(b);
                    State::Sub
                }
                (State::SubIac, SE) => {
                    self.subnegotiation(&mut reply);
                    State::Data
                }
                (State::SubIac, IAC) => {
                    self.sub.push(IAC);
                    State::Sub
                }
                (State::SubIac, _) => State::Data,
            };
        }
        (show, reply)
    }

    fn option(&mut self, cmd: u8, opt: u8, reply: &mut Vec<u8>) {
        match cmd {
            WILL if THEIRS.contains(&opt) => {
                if self.theirs.insert(opt) {
                    reply.extend([IAC, DO, opt]);
                }
            }
            WILL => {
                if self.refused.insert((WILL, opt)) {
                    reply.extend([IAC, DONT, opt]);
                }
            }
            WONT => {
                if self.theirs.remove(&opt) {
                    reply.extend([IAC, DONT, opt]);
                }
            }
            DO if OURS.contains(&opt) => {
                if self.ours.insert(opt) {
                    reply.extend([IAC, WILL, opt]);
                }
                if opt == NAWS {
                    reply.extend(self.naws());
                }
            }
            DO => {
                if self.refused.insert((DO, opt)) {
                    reply.extend([IAC, WONT, opt]);
                }
            }
            DONT => {
                if self.ours.remove(&opt) {
                    reply.extend([IAC, WONT, opt]);
                }
            }
            _ => {}
        }
    }

    fn subnegotiation(&mut self, reply: &mut Vec<u8>) {
        // TTYPE SEND → TTYPE IS <name>.
        if self.sub.first() == Some(&TTYPE) && self.sub.get(1) == Some(&1) {
            reply.extend([IAC, SB, TTYPE, 0]);
            reply.extend(b"XTERM-256COLOR");
            reply.extend([IAC, SE]);
        }
    }

    fn naws(&self) -> Vec<u8> {
        let mut out = vec![IAC, SB, NAWS];
        for b in [self.cols.to_be_bytes(), self.rows.to_be_bytes()].concat() {
            out.push(b);
            if b == IAC {
                out.push(IAC);
            }
        }
        out.extend([IAC, SE]);
        out
    }

    /// The terminal changed size: what to tell the server, if it asked to know.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Option<Vec<u8>> {
        self.cols = cols;
        self.rows = rows;
        self.ours.contains(&NAWS).then(|| self.naws())
    }

    /// Keystrokes to send: IAC doubled, and Return as CR NUL unless binary.
    pub fn encode(&self, data: &[u8]) -> Vec<u8> {
        let binary = self.ours.contains(&BINARY);
        let mut out = Vec::with_capacity(data.len() + 2);
        for &b in data {
            out.push(b);
            if b == IAC {
                out.push(IAC);
            } else if b == b'\r' && !binary {
                out.push(0);
            }
        }
        out
    }

    /// A server that hasn't taken the echo leaves it to the client, as telnet always has.
    pub fn local_echo(&self) -> bool {
        !self.theirs.contains(&ECHO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_text_and_answers_options() {
        let mut t = Telnet::new(80, 24);
        let (show, reply) = t.feed(&[b'h', b'i', IAC, WILL, ECHO, IAC, WILL, SGA, IAC, DO, TTYPE, IAC, DO, 39, b'!']);
        assert_eq!(show, b"hi!");
        assert_eq!(reply, [IAC, DO, ECHO, IAC, DO, SGA, IAC, WILL, TTYPE, IAC, WONT, 39]);
        assert!(!t.local_echo());
        // Asked again: no second answer, no loop.
        assert_eq!(t.feed(&[IAC, WILL, ECHO, IAC, DO, 39]).1, Vec::<u8>::new());
    }

    #[test]
    fn says_type_and_size() {
        let mut t = Telnet::new(120, 40);
        let (_, reply) = t.feed(&[IAC, SB, TTYPE, 1, IAC, SE]);
        assert_eq!(&reply[..4], [IAC, SB, TTYPE, 0]);
        assert!(reply.ends_with(b"XTERM-256COLOR\xff\xf0"));
        assert_eq!(t.resize(100, 30), None, "no NAWS until the server asks");
        let (_, reply) = t.feed(&[IAC, DO, NAWS]);
        assert_eq!(reply, [IAC, WILL, NAWS, IAC, SB, NAWS, 0, 100, 0, 30, IAC, SE]);
        assert_eq!(t.resize(255, 24), Some(vec![IAC, SB, NAWS, 0, 255, 255, 0, 24, IAC, SE]));
    }

    #[test]
    fn escapes_what_it_sends_and_reads() {
        let t = Telnet::new(80, 24);
        assert_eq!(t.encode(b"ls\r"), b"ls\r\0");
        assert_eq!(t.encode(&[IAC]), [IAC, IAC]);
        assert!(t.local_echo());
        let mut t = Telnet::new(80, 24);
        // A split IAC IAC, and a subnegotiation across two reads.
        assert_eq!(t.feed(&[b'a', IAC]).0, b"a");
        assert_eq!(t.feed(&[IAC, b'b', IAC, SB, TTYPE]).0, [IAC, b'b']);
        assert_eq!(t.feed(&[1, IAC, SE, b'c']).0, b"c");
    }
}

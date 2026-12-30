//! The Net4CPC: a WIZnet W5100S at `&FD20-&FD23`, whose four sockets are the host's. Registers and ports as in Caprice32's
//! `net4cpc.cpp`; interrupt bits, LISTEN and the version from the W5100S data sheet. The network settings a program writes (address,
//! gateway) are kept but not used: the host's own are. A listening socket takes connections from this computer only.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

const SOCKETS: usize = 4;
const BUFFER: u16 = 2048;
const MASK: u16 = BUFFER - 1;
const VERSION: usize = 0x0080;

// A socket's registers, from `0x400 + 0x100 * socket`.
const MODE: usize = 0x00;
const COMMAND: usize = 0x01;
const INTERRUPT: usize = 0x02;
const STATUS: usize = 0x03;
const PORT: usize = 0x04;
const PEER: usize = 0x0C;
const PEER_PORT: usize = 0x10;
const TX_FREE: usize = 0x20;
const TX_READ: usize = 0x22;
const TX_WRITE: usize = 0x24;
const RX_SIZE: usize = 0x26;
const RX_READ: usize = 0x28;

const CLOSED: u8 = 0x00;
const INIT: u8 = 0x13;
const LISTENING: u8 = 0x14;
const CONNECTING: u8 = 0x15;
const ESTABLISHED: u8 = 0x17;
const CLOSE_WAIT: u8 = 0x1C;
const UDP: u8 = 0x22;

const CONNECTED: u8 = 0x01;
const DISCONNECTED: u8 = 0x02;
const RECEIVED: u8 = 0x04;
const TIMED_OUT: u8 = 0x08;
const SENT: u8 = 0x10;

#[derive(Debug, Default)]
enum Link {
    #[default]
    None,
    Connecting(Receiver<Option<TcpStream>>),
    Listening(TcpListener),
    Tcp(TcpStream),
    Udp(UdpSocket),
}

#[derive(Debug, Default)]
struct Socket {
    link: Link,
    /// Sent by the program, not yet taken by the host.
    out: VecDeque<u8>,
    received: u16,
}

#[derive(Debug)]
pub(crate) struct Net4Cpc {
    memory: Box<[u8; 0x8000]>,
    address: u16,
    sockets: [Socket; SOCKETS],
}

impl Net4Cpc {
    pub(crate) fn new() -> Self {
        let mut chip = Self {
            memory: Box::new([0; 0x8000]),
            address: 0,
            sockets: Default::default(),
        };
        chip.reset();
        chip
    }

    pub(crate) fn reset(&mut self) {
        self.memory.fill(0);
        self.address = 0;
        self.sockets = Default::default();
        // Indirect bus mode with auto-increment: programs look for this value.
        self.memory[0] = 0x03;
        self.memory[VERSION] = 0x51;
    }

    pub(crate) fn read(&mut self, register: u8) -> u8 {
        let [high, low] = self.address.to_be_bytes();
        match register {
            0 => self.memory[0],
            1 => high,
            2 => low,
            _ => {
                let at = usize::from(self.address & 0x7FFF);
                if let Some((socket, offset)) = socket_register(at)
                    && matches!(offset, INTERRUPT | STATUS | TX_FREE..=0x21 | RX_SIZE..=0x27)
                {
                    self.poll(socket);
                }
                self.advance();
                self.memory[at]
            }
        }
    }

    pub(crate) fn write(&mut self, register: u8, value: u8) {
        let [high, low] = self.address.to_be_bytes();
        match register {
            // Bit 7 resets the chip.
            0 if value & 0x80 != 0 => self.reset(),
            0 => self.memory[0] = value,
            1 => self.address = u16::from_be_bytes([value, low]),
            2 => self.address = u16::from_be_bytes([high, value]),
            _ => {
                let at = usize::from(self.address & 0x7FFF);
                self.advance();
                match socket_register(at) {
                    Some((socket, COMMAND)) => self.command(socket, value),
                    Some((_, INTERRUPT)) => self.memory[at] &= !value,
                    Some((_, STATUS)) => {}
                    _ if at == VERSION => {}
                    _ => self.memory[at] = value,
                }
            }
        }
    }

    fn advance(&mut self) {
        if self.memory[0] & 0x02 != 0 {
            self.address = self.address.wrapping_add(1);
        }
    }

    fn word(&self, socket: usize, offset: usize) -> u16 {
        let at = base(socket) + offset;
        u16::from_be_bytes([self.memory[at], self.memory[at + 1]])
    }

    fn set_word(&mut self, socket: usize, offset: usize, value: u16) {
        let at = base(socket) + offset;
        self.memory[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }

    fn set_status(&mut self, socket: usize, status: u8, interrupt: u8) {
        self.memory[base(socket) + STATUS] = status;
        self.memory[base(socket) + INTERRUPT] |= interrupt;
    }

    fn peer(&self, socket: usize) -> SocketAddr {
        let at = base(socket) + PEER;
        let [a, b, c, d] = [0, 1, 2, 3].map(|n| self.memory[at + n]);
        SocketAddrV4::new(Ipv4Addr::new(a, b, c, d), self.word(socket, PEER_PORT)).into()
    }

    fn command(&mut self, socket: usize, command: u8) {
        let status = self.memory[base(socket) + STATUS];
        match command {
            0x01 => self.open(socket),
            0x02 if status == INIT => {
                let port = self.word(socket, PORT);
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                    .and_then(|l| l.set_nonblocking(true).map(|()| l));
                match listener {
                    Ok(listener) => {
                        self.sockets[socket].link = Link::Listening(listener);
                        self.set_status(socket, LISTENING, 0);
                    }
                    Err(_) => self.close(socket, 0),
                }
            }
            0x04 if status == INIT => {
                let (tell, told) = channel();
                let peer = self.peer(socket);
                std::thread::spawn(move || {
                    let stream = TcpStream::connect_timeout(&peer, Duration::from_secs(10))
                        .and_then(|s| s.set_nonblocking(true).map(|()| s));
                    let _ = tell.send(stream.ok());
                });
                self.sockets[socket].link = Link::Connecting(told);
                self.set_status(socket, CONNECTING, 0);
            }
            0x08 => self.close(socket, DISCONNECTED),
            0x10 => self.close(socket, 0),
            0x20 => self.send(socket),
            0x40 => self.poll(socket),
            _ => {}
        }
        // The command register reads 0 again: the command was taken.
        self.memory[base(socket) + COMMAND] = 0;
    }

    fn open(&mut self, socket: usize) {
        self.close(socket, 0);
        for register in [TX_READ, TX_WRITE, RX_READ, RX_SIZE] {
            self.set_word(socket, register, 0);
        }
        self.memory[base(socket) + INTERRUPT] = 0;
        match self.memory[base(socket) + MODE] & 0x0F {
            1 => self.set_status(socket, INIT, 0),
            2 => {
                let link = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
                    .and_then(|s| s.set_nonblocking(true).map(|()| s));
                if let Ok(link) = link {
                    self.sockets[socket].link = Link::Udp(link);
                    self.set_status(socket, UDP, 0);
                }
            }
            _ => return,
        }
        self.set_word(socket, TX_FREE, BUFFER);
    }

    fn close(&mut self, socket: usize, interrupt: u8) {
        self.poll(socket);
        self.sockets[socket] = Socket::default();
        self.set_status(socket, CLOSED, interrupt);
        self.set_word(socket, TX_FREE, 0);
        self.set_word(socket, RX_SIZE, 0);
    }

    fn send(&mut self, socket: usize) {
        let (from, to) = (self.word(socket, TX_READ), self.word(socket, TX_WRITE));
        let data: Vec<u8> = (0..to.wrapping_sub(from).min(BUFFER))
            .map(|n| {
                self.memory[0x4000 + socket * 0x800 + usize::from(from.wrapping_add(n) & MASK)]
            })
            .collect();
        let peer = self.peer(socket);
        let Socket { link, out, .. } = &mut self.sockets[socket];
        match link {
            Link::Udp(link) => {
                let _ = link.send_to(&data, peer);
            }
            Link::Tcp(_) => {
                let room = usize::from(BUFFER) - out.len();
                out.extend(data.into_iter().take(room));
            }
            _ => return,
        }
        self.set_word(socket, TX_READ, to);
        self.memory[base(socket) + INTERRUPT] |= SENT;
        self.poll(socket);
    }

    /// Moves what is waiting between the host's socket and the chip, without blocking.
    fn poll(&mut self, socket: usize) {
        match &self.sockets[socket].link {
            // What came before the peer closed can still be read.
            Link::None if self.memory[base(socket) + STATUS] == CLOSED => return,
            Link::None => {}
            Link::Connecting(told) => match told.try_recv() {
                Ok(Some(stream)) => {
                    self.sockets[socket].link = Link::Tcp(stream);
                    self.set_status(socket, ESTABLISHED, CONNECTED);
                }
                Err(TryRecvError::Empty) => return,
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    self.sockets[socket].link = Link::None;
                    self.set_status(socket, CLOSED, TIMED_OUT);
                    return;
                }
            },
            Link::Listening(listener) => {
                let Ok((stream, from)) = listener.accept() else {
                    return;
                };
                let _ = stream.set_nonblocking(true);
                if let SocketAddr::V4(from) = from {
                    let at = base(socket) + PEER;
                    self.memory[at..at + 4].copy_from_slice(&from.ip().octets());
                    self.set_word(socket, PEER_PORT, from.port());
                }
                self.sockets[socket].link = Link::Tcp(stream);
                self.set_status(socket, ESTABLISHED, CONNECTED);
            }
            Link::Tcp(_) | Link::Udp(_) => {}
        }
        self.flush(socket);
        let read = self.word(socket, RX_READ);
        let waiting = self.sockets[socket].received.wrapping_sub(read);
        let room = usize::from(BUFFER.saturating_sub(waiting));
        let mut data = [0; BUFFER as usize + 8];
        let taken = match &mut self.sockets[socket].link {
            Link::Tcp(stream) if room > 0 => match stream.read(&mut data[..room]) {
                Ok(0) => {
                    self.sockets[socket].link = Link::None;
                    self.set_status(socket, CLOSE_WAIT, DISCONNECTED);
                    0
                }
                Ok(count) => count,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => 0,
                Err(_) => {
                    self.sockets[socket].link = Link::None;
                    self.set_status(socket, CLOSED, DISCONNECTED);
                    0
                }
            },
            // Every datagram comes behind its sender's address, port and length.
            Link::Udp(link) if room > 8 => match link.recv_from(&mut data[8..room]) {
                Ok((count, SocketAddr::V4(from))) => {
                    data[..4].copy_from_slice(&from.ip().octets());
                    data[4..6].copy_from_slice(&from.port().to_be_bytes());
                    data[6..8].copy_from_slice(&(count as u16).to_be_bytes());
                    count + 8
                }
                _ => 0,
            },
            _ => 0,
        };
        for &byte in &data[..taken] {
            let at = &mut self.sockets[socket].received;
            self.memory[0x6000 + socket * 0x800 + usize::from(*at & MASK)] = byte;
            *at = at.wrapping_add(1);
        }
        if taken > 0 {
            self.memory[base(socket) + INTERRUPT] |= RECEIVED;
        }
        let waiting = self.sockets[socket].received.wrapping_sub(read);
        self.set_word(socket, RX_SIZE, waiting);
    }

    fn flush(&mut self, socket: usize) {
        let Socket { link, out, .. } = &mut self.sockets[socket];
        if let Link::Tcp(stream) = link {
            while let (front, _) = out.as_slices()
                && !front.is_empty()
                && let Ok(count @ 1..) = stream.write(front)
            {
                out.drain(..count);
            }
        }
        let free = BUFFER - out.len() as u16;
        self.set_word(socket, TX_FREE, free);
    }
}

fn base(socket: usize) -> usize {
    0x400 + socket * 0x100
}

fn socket_register(at: usize) -> Option<(usize, usize)> {
    (0x400..0x800)
        .contains(&at)
        .then(|| ((at - 0x400) >> 8, at & 0xFF))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poke(chip: &mut Net4Cpc, address: usize, bytes: &[u8]) {
        chip.write(1, (address >> 8) as u8);
        chip.write(2, address as u8);
        for &byte in bytes {
            chip.write(3, byte);
        }
    }

    fn peek<const N: usize>(chip: &mut Net4Cpc, address: usize) -> [u8; N] {
        chip.write(1, (address >> 8) as u8);
        chip.write(2, address as u8);
        [(); N].map(|()| chip.read(3))
    }

    fn wait(chip: &mut Net4Cpc, what: impl Fn(&mut Net4Cpc) -> bool) {
        for _ in 0..500 {
            if what(chip) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the socket did not get there");
    }

    #[test]
    fn a_program_talks_to_a_host_over_tcp() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let echo = std::thread::spawn(move || {
            let (mut peer, _) = server.accept().unwrap();
            let mut data = [0; 5];
            peer.read_exact(&mut data).unwrap();
            data.reverse();
            peer.write_all(&data).unwrap();
        });
        let mut chip = Net4Cpc::new();
        assert_eq!(chip.read(0), 0x03);
        poke(&mut chip, 0x400, &[1, 1]);
        assert_eq!(peek(&mut chip, 0x403), [INIT]);
        poke(&mut chip, 0x40C, &[127, 0, 0, 1]);
        poke(&mut chip, 0x410, &port.to_be_bytes());
        poke(&mut chip, 0x401, &[0x04]);
        wait(&mut chip, |c| peek(c, 0x403) == [ESTABLISHED]);
        poke(&mut chip, 0x4000, b"HELLO");
        poke(&mut chip, 0x424, &[0, 5]);
        poke(&mut chip, 0x401, &[0x20]);
        wait(&mut chip, |c| peek(c, 0x426) == [0, 5]);
        assert_eq!(&peek::<5>(&mut chip, 0x6000), b"OLLEH");
        poke(&mut chip, 0x428, &[0, 5]);
        poke(&mut chip, 0x401, &[0x40]);
        assert_eq!(peek(&mut chip, 0x426), [0, 0]);
        wait(&mut chip, |c| peek(c, 0x403) == [CLOSE_WAIT]);
        echo.join().unwrap();
    }

    #[test]
    fn a_datagram_comes_with_its_sender() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let mut chip = Net4Cpc::new();
        poke(&mut chip, 0x700, &[2, 1]);
        assert_eq!(peek(&mut chip, 0x703), [UDP]);
        poke(&mut chip, 0x70C, &[127, 0, 0, 1]);
        poke(&mut chip, 0x710, &port.to_be_bytes());
        poke(&mut chip, 0x5800, b"PING");
        poke(&mut chip, 0x724, &[0, 4]);
        poke(&mut chip, 0x701, &[0x20]);
        let mut data = [0; 16];
        let (count, from) = server.recv_from(&mut data).unwrap();
        assert_eq!(&data[..count], b"PING");
        server.send_to(b"PO", from).unwrap();
        wait(&mut chip, |c| peek(c, 0x726) == [0, 10]);
        let [hi, lo] = port.to_be_bytes();
        assert_eq!(
            peek(&mut chip, 0x7800),
            [127, 0, 0, 1, hi, lo, 0, 2, b'P', b'O']
        );
    }
}

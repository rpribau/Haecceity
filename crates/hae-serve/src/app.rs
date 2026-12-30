//! The desktop app's engine (`hae serve --app`, DESKTOP-APP.md §3, S1, S2): the wire on one socket
//! pair the window program made and gave this process as its input and output. Nothing listens and
//! there is no token. The other end is a person's front end because of how the engine is started, so
//! the connection decides trust as a paired browser does; it ends when the socket closes.

use std::sync::Arc;

use hae_protocol::wire::Transport;

use crate::Server;
use crate::mux::{self, Parent};
use crate::stdio::serve_lines;

/// This end of the socket pair. No other descriptor of this process is the socket any more.
#[cfg(unix)]
pub struct Channel(std::os::unix::net::UnixStream);

#[cfg(unix)]
impl Channel {
    /// Takes the socket off this process's input and output, and leaves `/dev/null` there: a child
    /// started without an input or output of its own then gets nothing (the copy kept here is
    /// close-on-exec), and nothing printed reaches the window. Call it before any child starts.
    /// An error when the two are not a connected Unix socket.
    pub fn take() -> std::io::Result<Self> {
        use std::os::fd::AsFd;
        use std::os::unix::net::UnixStream;
        let out = UnixStream::from(std::io::stdout().as_fd().try_clone_to_owned()?);
        let channel = UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
        out.peer_addr()?;
        channel.peer_addr()?;
        let null = std::fs::File::options()
            .read(true)
            .write(true)
            .open("/dev/null")?;
        nix::unistd::dup2_stdin(&null)?;
        nix::unistd::dup2_stdout(&null)?;
        Ok(Self(channel))
    }

    /// SIDEBAR.md [S109]: tells a parent of another version which one this is. Its last word: nothing
    /// was started.
    pub fn of_another_version(mut self, version: &str) {
        use std::io::Write;
        let _ = writeln!(self.0, "!\tversion\t{version}");
    }

    /// Serves the one connection until the window closes it, or dies; the connections of several
    /// pages, by their numbers, when a parent carries them; `behind`: that parent is a `hae serve`.
    pub(crate) async fn serve(
        self,
        server: Arc<Server>,
        parent: Option<Parent>,
        behind: bool,
    ) -> std::io::Result<()> {
        self.0.set_nonblocking(true)?;
        let (reader, writer) = tokio::net::UnixStream::from_std(self.0)?.into_split();
        let reader = tokio::io::BufReader::new(reader);
        match parent {
            Some(parent) => {
                let transport = match behind {
                    true => Transport::Behind,
                    false => Transport::App,
                };
                mux::serve(server, transport, parent, reader, writer).await
            }
            None => serve_lines(server, Transport::App, reader, writer).await,
        }
    }
}

/// There is no desktop app here.
#[cfg(not(unix))]
pub enum Channel {}

#[cfg(not(unix))]
impl Channel {
    pub fn take() -> std::io::Result<Self> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    pub fn of_another_version(self, _: &str) {
        match self {}
    }

    pub(crate) async fn serve(
        self,
        _: Arc<Server>,
        _: Option<Parent>,
        _: bool,
    ) -> std::io::Result<()> {
        match self {}
    }
}

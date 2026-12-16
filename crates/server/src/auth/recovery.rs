//! Only a process on the web host, running as the application user
//! or root, may arm recovery. The SSH command sends a digest to the
//! running process over a private Unix socket. A restart disarms it.
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixListener;

use super::State;
use super::token::SessionToken;

const SOCKET: &str = "/tmp/telemetry-owner.sock";
const TIMEOUT: Duration = Duration::from_secs(3);

/// Issue a single code for an authenticated operator to copy. No secret
/// appears on argv, in a service variable, in a URL, or in a server log.
///
/// # Errors
/// Returns an error when the service has no recovery channel or fails
/// to acknowledge the new digest.
pub fn issue(output: &mut impl Write) -> io::Result<()> {
    request(SOCKET.as_ref(), output)
}

fn request(path: &Path, output: &mut impl Write) -> io::Result<()> {
    let code = SessionToken::generate().map_err(io::Error::other)?;
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(&code.digest())?;
    let mut ack = [0];
    stream.read_exact(&mut ack)?;
    if ack != [1] {
        return Err(io::Error::other("recovery unavailable"));
    }
    writeln!(output, "{}", code.to_hex())
}

/// Owned by the same future that waits for the shutdown signal. No
/// network interface exposes the operator's command.
pub struct Channel {
    listener: UnixListener,
    uid: u32,
    auth: State,
}

impl Channel {
    /// Bind only after the application's TCP port has been claimed.
    ///
    /// # Errors
    /// Fails if the socket cannot be restricted to the service account.
    pub fn bind(auth: State) -> io::Result<Self> {
        Self::at(Path::new(SOCKET), auth)
    }

    fn at(path: &Path, auth: State) -> io::Result<Self> {
        if let Ok(existing) = fs::symlink_metadata(path) {
            if !existing.file_type().is_socket() {
                return Err(io::Error::other("unexpected recovery path"));
            }
            fs::remove_file(path)?;
        }
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        let uid = fs::symlink_metadata(path)?.uid();
        Ok(Self {
            listener,
            uid,
            auth,
        })
    }

    /// # Errors
    /// Stops the service if the listening socket fails.
    pub async fn run(self) -> io::Result<()> {
        let service = self
            .auth
            .0
            .passkeys
            .as_ref()
            .ok_or_else(|| io::Error::other("disabled"))?;
        loop {
            let (mut client, _) = self.listener.accept().await?;
            let Ok(peer) = client.peer_cred() else {
                continue;
            };
            if peer.uid() != 0 && peer.uid() != self.uid {
                continue;
            }
            // A client that goes away can run the command again.
            let _result = tokio::time::timeout(TIMEOUT, async {
                let mut digest = [0; 32];
                client.read_exact(&mut digest).await?;
                service.arm(digest, self.auth.now());
                client.write_all(&[1]).await
            })
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_issuing_client_receives_the_code() {
        // macOS limits a Unix socket path to 103 bytes.
        let path = std::path::PathBuf::from(format!(
            "/tmp/telemetry-{}.sock",
            SessionToken::generate().unwrap().to_hex()
        ));
        let peer = path.clone();
        let auth = crate::auth::unit_test_state();
        let channel = Channel::at(&path, auth.clone()).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let task = tokio::spawn(channel.run());
        let code = tokio::task::spawn_blocking(move || {
            let mut output = Vec::new();
            request(&peer, &mut output).unwrap();
            String::from_utf8(output).unwrap()
        })
        .await
        .unwrap();
        assert!(SessionToken::from_hex(code.trim()).is_some());
        assert!(
            auth.0
                .passkeys
                .as_ref()
                .unwrap()
                .accepts(code.trim(), auth.now())
        );
        fs::remove_file(path).unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
    }
}

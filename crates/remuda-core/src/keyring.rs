use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::child::{self, Ran};
use crate::fsx::Changed;
use crate::keychain::{self, Item, Keychain};

const WAIT: Duration = Duration::from_secs(5);
const NO_TOOL: &str = "the login belongs in the system keyring, which remuda reaches through \
     `secret-tool`: install it (libsecret, or libsecret-tools on Debian)";
const ENCODED: &str = "go-keyring-base64:";

/// Runs libsecret's `secret-tool`.
pub trait SecretTool: Send + Sync {
    fn run(&self, args: &[&str], input: Option<&[u8]>) -> Result<Ran>;
}

pub struct Tool(pub PathBuf);

impl SecretTool for Tool {
    fn run(&self, args: &[&str], input: Option<&[u8]>) -> Result<Ran> {
        child::run_fed("secret-tool", &self.0, args, input, WAIT, 1024 * 1024)
            .context("the system keyring did not answer; it may be locked")
    }
}

#[derive(Debug, PartialEq)]
pub enum Held {
    Text(String),
    Missing,
    /// No keyring answers in this session.
    Unavailable,
}

/// One password in the system keyring, stored the way a Go program using
/// go-keyring stores its own.
pub enum Keyring {
    Mac(Keychain),
    SecretService {
        tool: Arc<dyn SecretTool>,
        service: &'static str,
        user: &'static str,
    },
    /// The session has a keyring, and nothing here can reach it.
    NoTool,
}

impl Keyring {
    /// None in a session without a keyring.
    pub fn from_env(service: &'static str, user: &'static str) -> Option<Self> {
        if let Some(security) = keychain::tool() {
            return Some(Keyring::Mac(Keychain::new(
                security,
                service.to_owned(),
                user.to_owned(),
            )));
        }
        if cfg!(target_os = "macos") || !session_bus() {
            return None;
        }
        Some(match secret_tool() {
            None => Keyring::NoTool,
            Some(program) => Keyring::SecretService {
                tool: Arc::new(Tool(program)),
                service,
                user,
            },
        })
    }

    pub fn read(&self) -> Result<Held> {
        match self {
            Keyring::NoTool => Ok(Held::Unavailable),
            Keyring::Mac(keychain) => Ok(match keychain.read()? {
                Item::Missing => Held::Missing,
                Item::Held(text) => Held::Text(match text.strip_prefix(ENCODED) {
                    None => text,
                    Some(encoded) => decode(encoded)
                        .with_context(|| format!("the Keychain's {}", keychain.service()))?,
                }),
            }),
            Keyring::SecretService {
                tool,
                service,
                user,
            } => {
                let ran = tool.run(&["lookup", "service", service, "username", user], None)?;
                Ok(match ran.ok {
                    true => Held::Text(
                        String::from_utf8(ran.out)
                            .map_err(|_| anyhow::anyhow!("the keyring's {service} is not text"))?,
                    ),
                    false if ran.said().is_empty() => Held::Missing,
                    false => Held::Unavailable,
                })
            }
        }
    }

    pub fn unreachable(&self) -> anyhow::Error {
        anyhow::anyhow!(match self {
            Keyring::NoTool => NO_TOOL,
            _ => "the system keyring, which may hold the login too, does not answer: unlock it",
        })
    }

    /// What it holds now, or [`Changed`] when that is not `over`.
    fn still(&self, over: Option<&Held>) -> Result<Held> {
        let now = self.read()?;
        if now != Held::Unavailable && over.is_some_and(|over| *over != now) {
            return Err(Changed.into());
        }
        Ok(now)
    }

    /// False, writing nothing, when no keyring answers. Fails with [`Changed`]
    /// when it no longer holds `over`.
    pub fn write(&self, text: &str, over: Option<&Held>) -> Result<bool> {
        match self {
            Keyring::NoTool => Err(self.unreachable()),
            Keyring::Mac(keychain) => {
                if over.is_some() {
                    self.still(over)?;
                }
                match keychain.write(&format!("{ENCODED}{}", STANDARD.encode(text)))? {
                    true => Ok(true),
                    false => bail!("the login is too long to be passed to `security`"),
                }
            }
            Keyring::SecretService {
                tool,
                service,
                user,
            } => {
                if self.still(over)? == Held::Unavailable {
                    return Ok(false);
                }
                let label = format!("--label=Password for '{user}' on '{service}'");
                let ran = tool.run(
                    &["store", &label, "service", service, "username", user],
                    Some(text.as_bytes()),
                )?;
                if !ran.ok {
                    bail!("the system keyring refused the login: {}", ran.said());
                }
                match self.read()? {
                    Held::Text(back) if back == text => Ok(true),
                    _ => bail!("the system keyring did not keep what was written"),
                }
            }
        }
    }

    /// Fails with [`Changed`] when it no longer holds `over`.
    pub fn delete(&self, over: Option<&Held>) -> Result<()> {
        match self {
            Keyring::NoTool => Err(self.unreachable()),
            Keyring::Mac(keychain) => {
                if over.is_some() {
                    self.still(over)?;
                }
                keychain.delete()
            }
            Keyring::SecretService {
                tool,
                service,
                user,
            } => {
                match self.still(over)? {
                    Held::Text(_) => {}
                    Held::Missing => return Ok(()),
                    Held::Unavailable => return Err(self.unreachable()),
                }
                let ran = tool.run(&["clear", "service", service, "username", user], None)?;
                match self.read()? {
                    Held::Text(_) => bail!("the system keyring kept the login: {}", ran.said()),
                    Held::Missing => Ok(()),
                    Held::Unavailable => Err(self.unreachable()),
                }
            }
        }
    }
}

fn decode(encoded: &str) -> Result<String> {
    let bytes = STANDARD
        .decode(encoded.trim())
        .context("holds a login that is not valid base64")?;
    String::from_utf8(bytes).context("holds a login that is not text")
}

fn set(var: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(var).filter(|v| !v.is_empty())
}

fn session_bus() -> bool {
    set("DBUS_SESSION_BUS_ADDRESS").is_some()
        || set("XDG_RUNTIME_DIR").is_some_and(|dir| PathBuf::from(dir).join("bus").exists())
}

fn secret_tool() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(program) = set("REMUDA_TEST_SECRET_TOOL") {
        return Some(program.into());
    }
    selvedge::proc::installed("secret-tool")
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use std::sync::Mutex;

    /// A Secret Service in memory holding one item, answering as
    /// `secret-tool` does.
    #[derive(Default)]
    pub struct Fake {
        pub item: Mutex<Option<String>>,
        pub absent: Mutex<bool>,
        pub refuses: Mutex<bool>,
        pub forgets: Mutex<bool>,
        /// Stops answering once it has stored.
        pub quits: Mutex<bool>,
        /// What the item becomes once it has been read.
        pub turns: Mutex<Option<String>>,
        pub calls: Mutex<Vec<Vec<String>>>,
    }

    impl Fake {
        pub fn keyring(self: &Arc<Self>) -> Keyring {
            Keyring::SecretService {
                tool: self.clone(),
                service: "gemini",
                user: "antigravity-unified",
            }
        }

        pub fn get(&self) -> Option<String> {
            self.item.lock().unwrap().clone()
        }

        pub fn put(&self, text: &str) {
            *self.item.lock().unwrap() = Some(text.to_owned());
        }
    }

    impl SecretTool for Fake {
        fn run(&self, args: &[&str], input: Option<&[u8]>) -> Result<Ran> {
            self.calls
                .lock()
                .unwrap()
                .push(args.iter().map(|a| (*a).to_owned()).collect());
            let ran = |ok: bool, out: &str, err: &str| Ran {
                ok,
                code: Some(i32::from(!ok)),
                out: out.as_bytes().to_vec(),
                err: err.as_bytes().to_vec(),
            };
            if *self.absent.lock().unwrap() {
                return Ok(ran(false, "", "secret-tool: no such service"));
            }
            let mut item = self.item.lock().unwrap();
            Ok(match args[0] {
                "lookup" => {
                    let found = match item.as_deref() {
                        Some(text) => ran(true, text, ""),
                        None => ran(false, "", ""),
                    };
                    if let Some(next) = self.turns.lock().unwrap().take() {
                        *item = Some(next);
                    }
                    found
                }
                _ if *self.refuses.lock().unwrap() => ran(false, "", "secret-tool: refused"),
                "store" => {
                    if !*self.forgets.lock().unwrap() {
                        *item = Some(String::from_utf8(input.unwrap().to_vec()).unwrap());
                    }
                    *self.absent.lock().unwrap() = *self.quits.lock().unwrap();
                    ran(true, "", "")
                }
                "clear" => {
                    *item = None;
                    ran(true, "", "")
                }
                other => panic!("secret-tool {other}"),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Fake;
    use super::*;

    #[test]
    fn a_password_goes_in_through_stdin_and_comes_back() {
        let fake = Arc::new(Fake::default());
        let ring = fake.keyring();
        assert_eq!(ring.read().unwrap(), Held::Missing);
        assert!(ring.write("synthetic-secret", None).unwrap());
        assert_eq!(ring.read().unwrap(), Held::Text("synthetic-secret".into()));
        let calls = fake.calls.lock().unwrap().clone();
        assert!(calls.iter().flatten().all(|a| !a.contains("synthetic")));
        assert!(calls.iter().any(|c| c
            == &[
                "store",
                "--label=Password for 'antigravity-unified' on 'gemini'",
                "service",
                "gemini",
                "username",
                "antigravity-unified",
            ]));
        ring.delete(None).unwrap();
        assert_eq!(fake.get(), None);
        ring.delete(None).unwrap();
    }

    #[test]
    fn a_keyring_that_does_not_answer_is_not_an_empty_one() {
        let fake = Arc::new(Fake::default());
        *fake.absent.lock().unwrap() = true;
        let ring = fake.keyring();
        assert_eq!(ring.read().unwrap(), Held::Unavailable);
        assert!(!ring.write("x", None).unwrap());
        let err = ring.delete(None).unwrap_err().to_string();
        assert!(err.contains("does not answer"), "{err}");
    }

    #[test]
    fn a_write_the_keyring_refuses_or_forgets_is_an_error() {
        let fake = Arc::new(Fake::default());
        let ring = fake.keyring();
        *fake.forgets.lock().unwrap() = true;
        let err = ring.write("x", None).unwrap_err().to_string();
        assert!(err.contains("did not keep"), "{err}");
        *fake.refuses.lock().unwrap() = true;
        let err = ring.write("x", None).unwrap_err().to_string();
        assert!(err.contains("refused"), "{err}");
        fake.put("held");
        let err = ring.delete(None).unwrap_err().to_string();
        assert!(err.contains("kept the login"), "{err}");
    }

    #[test]
    fn a_session_with_a_keyring_and_no_tool_says_what_to_install() {
        let err = Keyring::NoTool.write("x", None).unwrap_err().to_string();
        assert!(err.contains("secret-tool"), "{err}");
        assert!(Keyring::NoTool.delete(None).is_err());
        assert_eq!(Keyring::NoTool.read().unwrap(), Held::Unavailable);
    }

    #[test]
    fn the_mac_keychain_holds_go_keyrings_encoding_and_reads_plain_text_too() {
        let fake = Arc::new(crate::securestorage::testing::Fake::default());
        let ring = Keyring::Mac(fake.keychain("gemini"));
        assert_eq!(ring.read().unwrap(), Held::Missing);
        assert!(ring.write(r#"{"a":"é"}"#, None).unwrap());
        assert_eq!(
            fake.get("gemini").unwrap(),
            format!("{ENCODED}{}", STANDARD.encode(r#"{"a":"é"}"#))
        );
        assert_eq!(ring.read().unwrap(), Held::Text(r#"{"a":"é"}"#.into()));
        fake.put("gemini", r#"{"b":1}"#);
        assert_eq!(ring.read().unwrap(), Held::Text(r#"{"b":1}"#.into()));
        fake.put("gemini", "go-keyring-base64:@@");
        assert!(ring.read().is_err());
        let err = ring.write(&"x".repeat(4000), None).unwrap_err().to_string();
        assert!(err.contains("too long"), "{err}");
        ring.delete(None).unwrap();
        assert_eq!(fake.get("gemini"), None);
    }

    #[test]
    fn the_real_program_is_fed_on_stdin() {
        let tmp = tempfile::tempdir().unwrap();
        let program = tmp.path().join("secret-tool");
        let item = tmp.path().join("item");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\ncase \"$1\" in lookup) cat {0} 2>/dev/null ;; store) cat > {0} ;; clear) rm -f {0} ;; esac\n",
                item.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ring = Keyring::SecretService {
            tool: Arc::new(Tool(program)),
            service: "gemini",
            user: "antigravity-unified",
        };
        assert_eq!(ring.read().unwrap(), Held::Missing);
        assert!(ring.write("synthetic", None).unwrap());
        assert_eq!(std::fs::read_to_string(&item).unwrap(), "synthetic");
        ring.delete(None).unwrap();
        assert!(!item.exists());
    }
}

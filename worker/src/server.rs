//! The RSSTube server, as a worker sees it: being let in once, then asking for work,
//! saying how it goes and sending files. The server never calls back.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

pub struct Server { address: String, key: Option<String>, key_file: PathBuf, agent: ureq::Agent }

#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// No answer, or not one of an RSSTube server's.
    Away(String),
    /// The server doesn't know this worker (any more).
    NotLetIn,
}

impl Server {
    /// `folder` keeps the key between runs.
    pub fn new(address: &str, folder: &Path) -> Server {
        let key_file = folder.join("key");
        let key = std::fs::read_to_string(&key_file).ok().map(|key| key.trim().to_string()).filter(|key| !key.is_empty());
        let agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_connect(Some(Duration::from_secs(10)))
            // A question for work is held open 25 seconds. A file may take hours to send.
            .timeout_recv_response(Some(Duration::from_secs(600))).build().into();
        Server { address: address.trim_end_matches('/').to_string(), key, key_file, agent }
    }

    pub fn is_let_in(&self) -> bool { self.key.is_some() }
    pub fn forget(&mut self) { self.key = None; let _ = std::fs::remove_file(&self.key_file); }

    fn read(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Trouble> {
        let mut answer = answer.map_err(|error| Trouble::Away(error.to_string()))?;
        match answer.status().as_u16() {
            200 => answer.body_mut().read_to_string().ok().and_then(|text| serde_json::from_str(&text).ok()).ok_or_else(|| Trouble::Away("not an RSSTube server".into())),
            401 | 403 => Err(Trouble::NotLetIn),
            status => Err(Trouble::Away(format!("it answered {status}"))),
        }
    }

    pub fn post(&self, path: &str, body: Value) -> Result<Value, Trouble> {
        let mut request = self.agent.post(format!("{}{path}", self.address)).header("Content-Type", "application/json");
        if let Some(key) = &self.key { request = request.header("Authorization", format!("Bearer {key}")); }
        Self::read(request.send(body.to_string()))
    }

    /// Sends a file as it lies on the disk.
    pub fn put(&self, path: &str, file: &Path) -> Result<Value, Trouble> {
        let lost = |error: std::io::Error| Trouble::Away(error.to_string());
        let file = File::open(file).map_err(lost)?;
        // Its length is said first: the server takes none it has no room for.
        let request = self.agent.put(format!("{}{path}", self.address)).header("Content-Length", file.metadata().map_err(lost)?.len().to_string())
            .header("Authorization", format!("Bearer {}", self.key.as_deref().unwrap_or("")));
        Self::read(request.send(ureq::SendBody::from_owned_reader(file)))
    }

    /// Brings a file the server gives this worker (an original to convert) to `to`.
    pub fn fetch(&self, path: &str, to: &Path) -> Result<(), Trouble> {
        let request = self.agent.get(format!("{}{path}", self.address)).header("Authorization", format!("Bearer {}", self.key.as_deref().unwrap_or("")));
        let mut answer = request.call().map_err(|error| Trouble::Away(error.to_string()))?;
        match answer.status().as_u16() {
            200 => {}
            401 | 403 => return Err(Trouble::NotLetIn),
            status => return Err(Trouble::Away(format!("it answered {status}"))),
        }
        let mut file = File::create(to).map_err(|error| Trouble::Away(error.to_string()))?;
        // A film is gigabytes: never held whole in memory.
        std::io::copy(&mut answer.body_mut().with_config().limit(u64::MAX).reader(), &mut file).map_err(|error| Trouble::Away(error.to_string()))?;
        Ok(())
    }

    /// Asks to be let in: the code is shown on the server's page, where an admin says yes.
    pub fn ask(&self, name: &str) -> Result<(String, String), Trouble> {
        let answer = self.post("/api/link/start", json!({ "device": name, "kind": "worker" }))?;
        match (answer["code"].as_str(), answer["secret"].as_str()) { (Some(code), Some(secret)) => Ok((code.into(), secret.into())), _ => Err(Trouble::Away(format!("it answered {answer}"))) }
    }

    /// Whether an admin said yes: `Ok(false)` is not yet, `NotLetIn` that the code ended.
    pub fn collect(&mut self, secret: &str) -> Result<bool, Trouble> {
        let answer = self.post("/api/link/collect", json!({ "secret": secret }))?;
        if answer["waiting"] == true { return Ok(false); }
        let Some(key) = answer["key"].as_str() else { return Err(Trouble::NotLetIn) };
        // A server that doesn't know workers would hand out an app's key: far too much.
        if answer["user"]["kind"] != "worker" { return Err(Trouble::Away("this server is too old for a worker: update it".into())); }
        std::fs::write(&self.key_file, key).map_err(|error| Trouble::Away(format!("the key can't be kept: {error}")))?;
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&self.key_file, std::fs::Permissions::from_mode(0o600)); }
        self.key = Some(key.to_string());
        Ok(true)
    }
}

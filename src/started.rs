//! What the last Start of each card created, so the board can open it again.

use openidea_plugin::{Error, host};
use serde_json::{Value, json};

use crate::terminal;

pub const NOTHING: &str = "Nothing was started from this card yet.";

/// Cards remembered per project.
const KEPT: usize = 1000;

/// One card of one task app in one project.
pub struct Place {
    pub root: String,
    pub app: String,
    pub key: String,
}

impl Place {
    fn slot(&self) -> String {
        format!("started:{}", self.root)
    }

    fn holds(&self, entry: &Value) -> bool {
        entry["app"] == self.app.as_str() && entry["key"] == self.key.as_str()
    }
}

pub enum Started {
    /// The id of an agent task.
    Agent(String),
    /// The key of a terminal session.
    Terminal(String),
}

impl Started {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Agent(_) => "agent",
            Self::Terminal(_) => "terminal",
        }
    }

    fn id(&self) -> &str {
        match self {
            Self::Agent(id) | Self::Terminal(id) => id,
        }
    }

    fn of(entry: &Value) -> Option<Self> {
        let id = |kind: &str| entry[kind].as_str().map(str::to_owned);
        id("agent")
            .map(Self::Agent)
            .or_else(|| id("terminal").map(Self::Terminal))
    }
}

/// The remembered entries, newest first, without those that can't be read.
fn read(raw: Option<&str>) -> Vec<Value> {
    let all = raw.and_then(|raw| serde_json::from_str(raw).ok());
    let Some(Value::Array(mut all)) = all else {
        return Vec::new();
    };
    all.retain(|entry| {
        entry["app"].is_string() && entry["key"].is_string() && Started::of(entry).is_some()
    });
    all
}

fn insert(mut all: Vec<Value>, place: &Place, started: &Started) -> Vec<Value> {
    all.retain(|entry| !place.holds(entry));
    all.insert(
        0,
        json!({ "app": place.app, "key": place.key, (started.kind()): started.id() }),
    );
    all.truncate(KEPT);
    all
}

pub fn recall(place: &Place) -> Option<Started> {
    let raw = host::storage::get(&place.slot()).ok()?;
    let all = read(raw.as_deref());
    Started::of(all.iter().find(|entry| place.holds(entry))?)
}

pub fn remember(place: &Place, started: &Started) -> Result<(), Error> {
    let slot = place.slot();
    let all = read(host::storage::get(&slot)?.as_deref());
    host::storage::set(&slot, &Value::from(insert(all, place, started)).to_string())
}

/// Opens what the last Start of this card created.
pub fn open(place: &Place) -> Result<(), Error> {
    let id = match recall(place).ok_or(NOTHING)? {
        Started::Agent(id) => id,
        Started::Terminal(key) => return terminal::show(&key, &place.key),
    };
    match host::execute_command("agents.openTask", Some(&id)) {
        Ok(_) => Ok(()),
        Err(Error::Denied(_)) => Err("Boardwalk isn't allowed to open the task. Allow ide.commands under Settings > Plugins > Boardwalk > Permissions, or open the task in the Agents window.".into()),
        Err(e) => Err(format!("Couldn't open the agent task: {e}. Look for it in the Agents window.").into()),
    }
}

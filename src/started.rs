//! What the last Start of each card created, so the board can open it again.

use openidea_plugin::{Error, host};
use serde_json::{Value, json};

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
}

impl Started {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Agent(_) => "agent",
        }
    }
}

/// The remembered entries, newest first, without those that can't be read.
fn read(raw: Option<&str>) -> Vec<Value> {
    let all = raw.and_then(|raw| serde_json::from_str(raw).ok());
    let Some(Value::Array(mut all)) = all else {
        return Vec::new();
    };
    all.retain(|entry| ["app", "key", "agent"].iter().all(|k| entry[k].is_string()));
    all
}

fn insert(mut all: Vec<Value>, place: &Place, started: &Started) -> Vec<Value> {
    all.retain(|entry| !place.holds(entry));
    let Started::Agent(id) = started;
    all.insert(
        0,
        json!({ "app": place.app, "key": place.key, "agent": id }),
    );
    all.truncate(KEPT);
    all
}

pub fn recall(place: &Place) -> Option<Started> {
    let raw = host::storage::get(&place.slot()).ok()?;
    let all = read(raw.as_deref());
    let entry = all.iter().find(|entry| place.holds(entry))?;
    Some(Started::Agent(entry["agent"].as_str()?.to_owned()))
}

pub fn remember(place: &Place, started: &Started) -> Result<(), Error> {
    let slot = place.slot();
    let all = read(host::storage::get(&slot)?.as_deref());
    host::storage::set(&slot, &Value::from(insert(all, place, started)).to_string())
}

/// Opens what the last Start of this card created.
pub fn open(place: &Place) -> Result<(), Error> {
    let Started::Agent(id) = recall(place).ok_or(NOTHING)?;
    match host::execute_command("agents.openTask", Some(&id)) {
        Ok(_) => Ok(()),
        Err(Error::Denied(_)) => Err("Boardwalk isn't allowed to open the task. Allow ide.commands under Settings > Plugins > Boardwalk > Permissions, or open the task in the Agents window.".into()),
        Err(e) => Err(format!("Couldn't open the agent task: {e}. Look for it in the Agents window.").into()),
    }
}

//! Task apps Boardwalk can talk to.
//!
//! To add one: write a module with a [`Spec`] and a [`Tracker`], add the spec to [`ALL`],
//! and declare its host and secret in `plugin.toml`. The board, the connection form, the
//! branch and the agent flow need no change.
//!
//! Shapes shared by all trackers:
//! - card: `key, summary, type, priority, statusId, status, category, assignee, assigneeId,
//!   parent, labels, updated`; `category` is `new`, `indeterminate` (started) or `done`.
//! - full card: the above plus `url, description, acceptance` (Markdown) and
//!   `comments: [{ author, at, text }]`, newest first.
//! - board: `columns: [{ name, statuses: [statusId] }], issues: [card], sprint, usesSprints, truncated`.

mod adf;
pub mod jira;
pub mod linear;

use openidea_plugin::{Error, HttpRequest, host};
use serde_json::{Value, json};

pub const ALL: &[Spec] = &[jira::SPEC, linear::SPEC];

pub trait Tracker {
    fn name(&self) -> &'static str;
    /// `{ id, name }`; also proves that the credentials work.
    fn me(&self) -> Result<Value, Failure>;
    /// `[{ id: string, name, project }]`
    fn boards(&self, query: &str) -> Result<Value, Failure>;
    fn board(&self, id: &str) -> Result<Value, Failure>;
    fn issue(&self, key: &str) -> Result<Value, Failure>;
    /// The statuses this card can move to now.
    fn moves(&self, key: &str) -> Result<Vec<Move>, Failure>;
    fn apply(&self, key: &str, to: &Move) -> Result<(), Failure>;
}

pub struct Spec {
    pub id: &'static str,
    pub name: &'static str,
    /// Declared in `plugin.toml`; holds the ready-made `Authorization` value.
    pub secret: &'static str,
    pub fields: &'static [Field],
    pub help: &'static str,
    /// Turns the form's values into what is stored, or explains what is wrong with them.
    pub login: fn(&dyn Fn(&str) -> String) -> Result<Login, Error>,
    pub open: fn(site: String) -> Box<dyn Tracker>,
}

pub struct Field {
    pub id: &'static str,
    pub label: &'static str,
    /// An HTML input type.
    pub kind: &'static str,
    pub placeholder: &'static str,
}

pub struct Login {
    /// Not secret: which server or workspace. May be empty.
    pub site: String,
    pub secret: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub id: String,
    pub status_id: String,
    pub status: String,
    pub category: String,
    /// Fields the tracker wants filled in first; the move is refused while there are any.
    pub required: Vec<String>,
}

pub struct Failure {
    pub status: u16,
    pub message: String,
}

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self { status: 0, message: message.into() }
    }
}

impl From<Failure> for Error {
    fn from(f: Failure) -> Self {
        f.message.into()
    }
}

pub fn find(id: &str) -> Result<&'static Spec, Error> {
    ALL.iter().find(|s| s.id == id).ok_or_else(|| "Unknown task app.".into())
}

impl Spec {
    fn site_key(&self) -> String {
        format!("site:{}", self.id)
    }

    pub fn connected(&self) -> bool {
        host::secret_is_set(self.secret) && matches!(host::storage::get(&self.site_key()), Ok(Some(_)))
    }

    pub fn client(&self) -> Result<Box<dyn Tracker>, Error> {
        match host::storage::get(&self.site_key())? {
            Some(site) if host::secret_is_set(self.secret) => Ok((self.open)(site)),
            _ => Err(format!("Connect to {} first.", self.name).into()),
        }
    }

    pub fn connect(&self, form: &dyn Fn(&str) -> String) -> Result<(), Error> {
        let login = (self.login)(form)?;
        host::secret_set(self.secret, &login.secret)?;
        if let Err(e) = (self.open)(login.site.clone()).me() {
            // Don't keep credentials that don't work.
            self.disconnect()?;
            return Err(e.into());
        }
        host::storage::set(&self.site_key(), &login.site)
    }

    pub fn disconnect(&self) -> Result<(), Error> {
        host::secret_delete(self.secret)?;
        host::storage::delete(&self.site_key())
    }

    /// What the connection form needs.
    pub fn describe(&self) -> Value {
        let fields: Vec<Value> =
            self.fields.iter().map(|f| json!({ "id": f.id, "label": f.label, "type": f.kind, "placeholder": f.placeholder })).collect();
        json!({ "id": self.id, "name": self.name, "help": self.help, "fields": fields, "connected": self.connected() })
    }
}

/// Sends an authorised JSON request. `reason` finds the tracker's own message in an error body.
pub fn request(spec: &Spec, method: &str, url: String, body: Option<Value>, reason: fn(&Value) -> Option<String>) -> Result<Value, Failure> {
    let app = spec.name;
    let mut req = HttpRequest { method: method.into(), url, ..Default::default() }
        .header("Authorization", &format!("{{{{secret:{}}}}}", spec.secret))
        .header("Accept", "application/json");
    if let Some(body) = body {
        req = req.header("Content-Type", "application/json");
        req.body = Some(body.to_string().into_bytes());
    }
    let res = host::fetch(&req).map_err(|e| Failure::new(format!("Couldn't reach {app}: {e}")))?;
    if res.status >= 400 {
        let detail = serde_json::from_slice::<Value>(&res.body).ok().and_then(|v| reason(&v));
        let message = match (res.status, detail) {
            (401, _) => format!("{app} rejected the sign-in. Check your credentials."),
            (429, _) => format!("{app}'s rate limit was reached. Wait a moment and try again."),
            (_, Some(detail)) => format!("{app}: {detail}"),
            (403, None) => format!("You don't have permission to do this in {app}."),
            (404, None) => format!("Not found in {app}, or you don't have permission to see it."),
            (code, None) => format!("{app} returned error {code}."),
        };
        return Err(Failure { status: res.status, message });
    }
    if res.body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&res.body).map_err(|_| Failure { status: res.status, message: format!("{app} sent an unexpected response.") })
}

/// Moves the card, unless the tracker wants fields filled in first.
pub fn move_card(tracker: &dyn Tracker, key: &str, to: &Move) -> Result<(), Failure> {
    if !to.required.is_empty() {
        return Err(Failure::new(format!("{} needs these fields filled in before “{}”: {}.", tracker.name(), to.status, to.required.join(", "))));
    }
    tracker.apply(key, to)
}

pub fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

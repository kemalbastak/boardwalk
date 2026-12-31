//! Task apps Boardwalk can talk to.
//!
//! To add one: write a module with a [`Spec`] and the seven functions of [`Tracker`], add its
//! `mod` line and its line in [`ALL`] here, and declare its host and secret in `plugin.toml`.
//! [`Spec::open`] gets the [`Login`]; pass its `secret` to [`request`]. The board, the
//! connection form, the branch and the agent flow need no change.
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

/// One slow call must not use up the time the next steps need.
const TIMEOUT_MS: u32 = 15_000;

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
    /// Turns the form's values into a login, or explains what is wrong with them.
    pub login: fn(&dyn Fn(&str) -> String) -> Result<Login, Error>,
    pub open: fn(Login) -> Box<dyn Tracker>,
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
    /// The `Authorization` value: the real one while it is tested, the host's placeholder once stored.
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
    /// The app's parsed error reply, `Null` if there is none. Never show or log it.
    pub body: Value,
}

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            status: 0,
            message: message.into(),
            body: Value::Null,
        }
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
            Some(site) if host::secret_is_set(self.secret) => Ok((self.open)(Login {
                site,
                secret: format!("{{{{secret:{}}}}}", self.secret),
            })),
            _ => Err(format!("Connect to {} first.", self.name).into()),
        }
    }

    pub fn connect(&self, form: &dyn Fn(&str) -> String) -> Result<(), Error> {
        let login = (self.login)(form)?;
        // Tested before it is stored: a login that doesn't work must not replace one that does.
        (self.open)(Login {
            site: login.site.clone(),
            secret: login.secret.clone(),
        })
        .me()?;
        host::secret_set(self.secret, &login.secret)?;
        host::storage::set(&self.site_key(), &login.site).inspect_err(|_| {
            // The new token must not stay paired with the old site.
            let _ = self.disconnect();
        })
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

/// Sends a JSON request with `auth` as its `Authorization` value. `reason` finds the tracker's own message in an error body.
pub fn request(
    spec: &Spec,
    auth: &str,
    method: &str,
    url: String,
    body: Option<Value>,
    reason: fn(&Value) -> Option<String>,
) -> Result<Value, Failure> {
    let app = spec.name;
    let mut req = HttpRequest { method: method.into(), url, timeout_ms: Some(TIMEOUT_MS), ..Default::default() }
        .header("Authorization", auth)
        .header("Accept", "application/json");
    if let Some(body) = body {
        req = req.header("Content-Type", "application/json");
        req.body = Some(body.to_string().into_bytes());
    }
    let res = host::fetch(&req).map_err(|e| {
        Failure::new(format!(
            "Couldn't reach {app}: {}",
            scrub(auth, &e.to_string())
        ))
    })?;
    let parsed = serde_json::from_slice::<Value>(&res.body).map(|v| scrub_all(auth, v));
    if res.status >= 400 {
        let body = parsed.unwrap_or_default();
        let detail = reason(&body);
        let message = match (res.status, detail) {
            (401, _) => format!("{app} rejected the sign-in. Check your credentials."),
            (429, _) => format!("{app}'s rate limit was reached. Wait a moment and try again."),
            (_, Some(detail)) => format!("{app}: {detail}"),
            (403, None) => format!("You don't have permission to do this in {app}."),
            (404, None) => format!("Not found in {app}, or you don't have permission to see it."),
            (code, None) => format!("{app} returned error {code}."),
        };
        return Err(Failure {
            status: res.status,
            message,
            body,
        });
    }
    if res.body.is_empty() {
        return Ok(Value::Null);
    }
    parsed.map_err(|_| Failure {
        status: res.status,
        ..Failure::new(format!("{app} sent an unexpected response."))
    })
}

/// The host hides only the secrets it filled in itself. A login that is still being tested is sent
/// as it is, so an app that quotes it must not bring it into a message.
fn scrub(auth: &str, text: &str) -> String {
    if is_placeholder(auth) {
        return text.to_owned();
    }
    let credentials = auth.rsplit(' ').next().unwrap_or(auth);
    text.replace(auth, "…").replace(credentials, "…")
}

fn is_placeholder(auth: &str) -> bool {
    auth.starts_with("{{secret:")
}

fn scrub_all(auth: &str, value: Value) -> Value {
    match value {
        value if is_placeholder(auth) => value,
        Value::String(text) => scrub(auth, &text).into(),
        Value::Array(items) => items.into_iter().map(|v| scrub_all(auth, v)).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(k, v)| (scrub(auth, &k), scrub_all(auth, v)))
            .collect(),
        other => other,
    }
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

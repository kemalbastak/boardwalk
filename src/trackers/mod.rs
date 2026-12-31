//! Task apps Boardwalk can talk to.
//!
//! An app can offer a second way to connect, a sign-in in the browser: fill in [`Spec::browser`].
//! What is stored for the app tells which way is in use ([`Stored`]).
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
//! - move: [`Move`]; an unknown target status has the `status_id` "", then the card isn't moved to a column.
//! - board: `columns: [{ name, statuses: [statusId] }], issues: [card], sprint, usesSprints, truncated`.

mod adf;
mod html;
pub mod jira;
pub mod linear;
pub mod signin;

use std::cmp::Reverse;

use openidea_plugin::sse::Parser;
use openidea_plugin::{Error, HttpRequest, host};
use serde_json::{Value, json};

use signin::Tokens;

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
    /// Reports the status the card ended in.
    fn apply(&self, key: &str, to: &Move) -> Result<Moved, Failure>;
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
    /// The second way to connect, for apps that offer a sign-in in the browser.
    pub browser: Option<Browser>,
}

pub struct Browser {
    pub service: signin::Service,
    /// Secrets declared in `plugin.toml`; they hold the bare tokens.
    pub access: &'static str,
    pub refresh: &'static str,
    pub help: &'static str,
    /// The sites the signed-in user can choose from; gets the `Authorization` value.
    #[expect(dead_code, reason = "called while signing in")]
    pub sites: fn(auth: &str) -> Result<Vec<Site>, Failure>,
    /// Gets the `Authorization` value and the id of the chosen board, "" if there is none.
    pub open: fn(auth: String, grant: Grant, board: &str) -> Box<dyn Tracker>,
}

/// What a browser sign-in leaves behind besides its tokens. Nothing in it is secret.
#[derive(Clone, Debug, PartialEq)]
pub struct Grant {
    pub site: String,
    pub cloud_id: String,
    pub client_id: String,
    pub token_url: String,
    pub revoke_url: String,
}

#[expect(dead_code, reason = "read while signing in")]
pub struct Site {
    pub cloud_id: String,
    pub name: String,
    pub address: String,
}

/// The stored value of a connection; it tells the two ways apart.
#[derive(Debug, PartialEq)]
pub enum Stored {
    /// The site of a [`Login`].
    Token(String),
    Browser(Grant),
}

fn stored(app: &str, raw: &str) -> Result<Stored, Error> {
    if !raw.starts_with('{') {
        return Ok(Stored::Token(raw.to_owned()));
    }
    Grant::from_json(raw)
        .map(Stored::Browser)
        .ok_or_else(|| reconnect(app))
}

fn reconnect(app: &str) -> Error {
    format!("Connect to {app} again.").into()
}

impl Grant {
    fn to_json(&self) -> String {
        json!({
            "site": self.site,
            "cloudId": self.cloud_id,
            "clientId": self.client_id,
            "tokenUrl": self.token_url,
            "revokeUrl": self.revoke_url,
        })
        .to_string()
    }

    fn from_json(raw: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(raw).ok()?;
        let text = |key: &str| {
            value[key]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        Some(Self {
            site: text("site")?,
            cloud_id: text("cloudId")?,
            client_id: text("clientId")?,
            token_url: text("tokenUrl")?,
            revoke_url: text("revokeUrl")?,
        })
    }
}

enum Way<'a> {
    None,
    /// With the site.
    Token(String),
    Browser(&'a Browser, Grant),
    /// Something is stored, but not a login this app can use.
    Broken,
}

/// Revokes a browser sign-in; returns a warning unless the service confirms it.
fn end(browser: &Browser, grant: Option<&Grant>) -> Option<String> {
    let confirmed = grant.is_some_and(|grant| signin::revoke(browser, grant, None));
    let app = browser.service.app;
    (!confirmed).then(|| format!(
        "Disconnected, but {app} didn't confirm that the sign-in was revoked. You can remove Boardwalk in your {app} account under connected apps."
    ))
}

/// Stands for a stored secret in a request; the host fills it in.
fn placeholder(secret: &str) -> String {
    format!("{{{{secret:{secret}}}}}")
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
    /// Empty if the app doesn't say which status this move leads to.
    pub status_id: String,
    pub status: String,
    pub category: String,
    /// Fields the tracker wants filled in first; the move is refused while there are any.
    pub required: Vec<String>,
}

/// The status a card is in after a move.
pub struct Moved {
    pub status_id: String,
    pub status: String,
    pub category: String,
}

impl From<&Move> for Moved {
    fn from(to: &Move) -> Self {
        Self {
            status_id: to.status_id.clone(),
            status: to.status.clone(),
            category: to.category.clone(),
        }
    }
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

    /// How the app is connected now. An error means that the storage can't be read.
    fn way(&self) -> Result<Way<'_>, Error> {
        let Some(raw) = host::storage::get(&self.site_key())? else {
            return Ok(Way::None);
        };
        Ok(match (stored(self.name, &raw), &self.browser) {
            (Ok(Stored::Token(site)), _) => Way::Token(site),
            (Ok(Stored::Browser(grant)), Some(browser)) => Way::Browser(browser, grant),
            _ => Way::Broken,
        })
    }

    /// The stored browser sign-in; without its grant if the stored value is broken.
    fn signed_in(&self) -> Option<(&Browser, Option<Grant>)> {
        match (self.way(), &self.browser) {
            (Ok(Way::Browser(browser, grant)), _) => Some((browser, Some(grant))),
            (Ok(Way::Broken), Some(browser)) => Some((browser, None)),
            _ => None,
        }
    }

    /// `"browser"` or `"token"`; `None` if the app isn't connected.
    fn connected_by(&self) -> Option<&'static str> {
        match self.way() {
            Ok(Way::Browser(browser, _)) if host::secret_is_set(browser.access) => Some("browser"),
            Ok(Way::Token(_)) if host::secret_is_set(self.secret) => Some("token"),
            _ => None,
        }
    }

    pub fn connected(&self) -> bool {
        self.connected_by().is_some()
    }

    /// `board`: the id of the chosen board, "" if there is none.
    pub fn client(&self, board: &str) -> Result<Box<dyn Tracker>, Error> {
        match self.way()? {
            Way::Browser(browser, grant) if host::secret_is_set(browser.access) => {
                let auth = format!("Bearer {}", placeholder(browser.access));
                Ok((browser.open)(auth, grant, board))
            }
            Way::Token(site) if host::secret_is_set(self.secret) => Ok((self.open)(Login {
                site,
                secret: placeholder(self.secret),
            })),
            Way::Broken => Err(reconnect(self.name)),
            _ => Err(format!("Connect to {} first.", self.name).into()),
        }
    }

    /// Returns a warning if the browser sign-in this replaces may still be valid.
    pub fn connect(&self, form: &dyn Fn(&str) -> String) -> Result<Option<String>, Error> {
        let login = (self.login)(form)?;
        // Tested before it is stored: a login that doesn't work must not replace one that does.
        (self.open)(Login {
            site: login.site.clone(),
            secret: login.secret.clone(),
        })
        .me()?;
        let before = self.signed_in();
        host::secret_set(self.secret, &login.secret)?;
        host::storage::set(&self.site_key(), &login.site).inspect_err(|_| {
            let _ = match before {
                // It doesn't use the new token, so it goes on working.
                Some((_, Some(_))) => host::secret_delete(self.secret),
                // The new token must not stay paired with the old site.
                _ => self.disconnect().map(drop),
            };
        })?;
        let Some((browser, grant)) = before else {
            return Ok(None);
        };
        let warning = end(browser, grant.as_ref());
        // The new login works without this; if tokens stay behind that may be valid, the warning says so.
        let _ = host::secret_delete(browser.access);
        let _ = host::secret_delete(browser.refresh);
        Ok(warning)
    }

    /// Stores a tested browser sign-in. A browser sign-in it replaces isn't revoked.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called at the end of a browser sign-in")
    )]
    pub fn keep(&self, tokens: &Tokens, grant: &Grant) -> Result<Option<String>, Error> {
        let browser = self
            .browser
            .as_ref()
            .ok_or("This app has no browser sign-in.")?;
        let before = self.signed_in();
        // The site decides which login is used, so it comes last: until then the old token works.
        host::secret_set(browser.refresh, &tokens.refresh)
            .and_then(|()| host::secret_set(browser.access, &tokens.access))
            .and_then(|()| host::storage::set(&self.site_key(), &grant.to_json()))
            .inspect_err(|_| {
                if before.is_some() {
                    // Its tokens may be overwritten already.
                    let _ = self.disconnect();
                } else {
                    let _ = host::secret_delete(browser.refresh);
                    let _ = host::secret_delete(browser.access);
                }
            })?;
        // Best effort: nothing uses the old token any more.
        let _ = host::secret_delete(self.secret);
        Ok(None)
    }

    /// Returns a warning if a browser sign-in may still be valid.
    pub fn disconnect(&self) -> Result<Option<String>, Error> {
        let Some((browser, grant)) = self.signed_in() else {
            host::secret_delete(self.secret)?;
            host::storage::delete(&self.site_key())?;
            return Ok(None);
        };
        let warning = end(browser, grant.as_ref());
        // All are tried before an error is returned: one that can't be deleted must not keep the others.
        let secrets = [browser.access, browser.refresh, self.secret].map(host::secret_delete);
        let site = host::storage::delete(&self.site_key());
        secrets
            .into_iter()
            .chain([site])
            .collect::<Result<(), _>>()?;
        Ok(warning)
    }

    /// What the connection form needs.
    pub fn describe(&self) -> Value {
        let fields: Vec<Value> =
            self.fields.iter().map(|f| json!({ "id": f.id, "label": f.label, "type": f.kind, "placeholder": f.placeholder })).collect();
        json!({ "id": self.id, "name": self.name, "help": self.help, "fields": fields, "connected": self.connected(),
            "signIn": self.browser.is_some(), "signInHelp": self.browser.as_ref().map_or("", |b| b.help), "way": self.connected_by() })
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
    let mut req = HttpRequest {
        method: method.into(),
        url,
        ..Default::default()
    }
    .header("Authorization", auth)
    .header("Accept", "application/json");
    if let Some(body) = body {
        req = req.header("Content-Type", "application/json");
        req.body = Some(body.to_string().into_bytes());
    }
    send(spec.name, req, &[auth], reason).map(|reply| reply.body)
}

pub struct Reply {
    pub body: Value,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "read by the browser sign-in's tracker")
    )]
    pub headers: Vec<(String, String)>,
}

/// Sends `req` within the time limit and reads the JSON reply. `raw`: the secrets this request
/// carries as they are, not as the host's placeholders; they are cut out of everything returned.
pub fn send(
    app: &str,
    mut req: HttpRequest,
    raw: &[&str],
    reason: fn(&Value) -> Option<String>,
) -> Result<Reply, Failure> {
    req.timeout_ms = Some(TIMEOUT_MS);
    let res = host::fetch(&req).map_err(|e| {
        Failure::new(format!(
            "Couldn't reach {app}: {}",
            scrub(raw, &e.to_string())
        ))
    })?;
    let parsed = if res.body.is_empty() {
        Ok(Value::Null)
    } else if is_event_stream(&res.headers) {
        Ok(events(&res.body))
    } else {
        serde_json::from_slice(&res.body)
    }
    .map(|body| scrub_all(raw, body));
    if res.status >= 400 {
        let body = parsed.unwrap_or_default();
        return Err(Failure {
            status: res.status,
            message: refusal(app, res.status, reason(&body)),
            body,
        });
    }
    match parsed {
        Ok(body) => Ok(Reply {
            body,
            headers: res
                .headers
                .iter()
                .map(|(name, value)| (scrub(raw, name), scrub(raw, value)))
                .collect(),
        }),
        Err(_) => Err(Failure {
            status: res.status,
            ..unexpected(app)
        }),
    }
}

fn is_event_stream(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        let kind = value.split(';').next().unwrap_or("").trim();
        name.eq_ignore_ascii_case("content-type") && kind.eq_ignore_ascii_case("text/event-stream")
    })
}

/// The JSON of each event; events that hold none, such as pings, are left out.
fn events(body: &[u8]) -> Value {
    let mut parser = Parser::new();
    let mut all = parser.push(body);
    // The parser waits for the blank line after an event, which the last one may lack.
    all.extend(parser.push(b"\n\n"));
    all.iter()
        .filter_map(|event| serde_json::from_str::<Value>(&event.data).ok())
        .collect()
}

/// What the user reads when `app` answers with an error `status`; `detail` is the app's own message.
fn refusal(app: &str, status: u16, detail: Option<String>) -> String {
    match (status, detail) {
        (401, _) => format!("{app} rejected the sign-in. Check your credentials."),
        (429, _) => format!("{app}'s rate limit was reached. Wait a moment and try again."),
        (_, Some(detail)) => format!("{app}: {detail}"),
        (403, None) => format!("You don't have permission to do this in {app}."),
        (404, None) => format!("Not found in {app}, or you don't have permission to see it."),
        (code, None) => format!("{app} returned error {code}."),
    }
}

fn unexpected(app: &str) -> Failure {
    Failure::new(format!("{app} sent an unexpected response."))
}

/// The host hides only the secrets it filled in itself. A login that is still being tested is sent
/// as it is, so an app that quotes it must not bring it into a message.
pub(super) fn scrub(raw: &[&str], text: &str) -> String {
    let mut hidden: Vec<&str> = raw
        .iter()
        .filter(|value| !is_placeholder(value))
        .flat_map(|value| [*value, value.rsplit(' ').next().unwrap_or(value)])
        .filter(|value| !value.is_empty())
        .collect();
    // One value can be part of another: the longer one must still be whole when it is looked for.
    hidden.sort_by_key(|value| Reverse(value.len()));
    hidden
        .iter()
        .fold(text.to_owned(), |text, value| text.replace(value, "…"))
}

fn is_placeholder(value: &str) -> bool {
    value.contains("{{secret:")
}

/// The host fills `{{secret:…}}` in every header and body. Text from a reply or typed by the user
/// goes through here before it is sent, so it can't pull a stored secret into a request.
pub fn outgoing<'a>(app: &str, value: &'a str) -> Result<&'a str, Failure> {
    if is_placeholder(value) {
        return Err(unexpected(app));
    }
    Ok(value)
}

fn scrub_all(raw: &[&str], value: Value) -> Value {
    match value {
        value if raw.iter().all(|v| is_placeholder(v)) => value,
        Value::String(text) => scrub(raw, &text).into(),
        Value::Array(items) => items.into_iter().map(|v| scrub_all(raw, v)).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(k, v)| (scrub(raw, &k), scrub_all(raw, v)))
            .collect(),
        other => other,
    }
}

/// Moves the card, unless the tracker wants fields filled in first.
pub fn move_card(tracker: &dyn Tracker, key: &str, to: &Move) -> Result<Moved, Failure> {
    if !to.required.is_empty() {
        return Err(Failure::new(format!("{} needs these fields filled in before “{}”: {}.", tracker.name(), to.status, to.required.join(", "))));
    }
    tracker.apply(key, to)
}

pub fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_values_of_both_ways() {
        let read = |raw: &str| stored("Jira", raw).map_err(|e| e.to_string());
        for site in ["acme.atlassian.net", ""] {
            assert_eq!(read(site), Ok(Stored::Token(site.into())));
        }

        let whole = json!({ "site": "s", "cloudId": "c", "clientId": "i", "tokenUrl": "t", "revokeUrl": "r" });
        let grant = Grant {
            site: "s".into(),
            cloud_id: "c".into(),
            client_id: "i".into(),
            token_url: "t".into(),
            revoke_url: "r".into(),
        };
        assert_eq!(read(&whole.to_string()), Ok(Stored::Browser(grant)));

        let broken = Err("Connect to Jira again.".to_owned());
        assert_eq!(read("{"), broken);
        for field in ["site", "cloudId", "clientId", "tokenUrl", "revokeUrl"] {
            for value in [Value::Null, "".into(), 1.into()] {
                let mut raw = whole.clone();
                raw[field] = value;
                assert_eq!(read(&raw.to_string()), broken, "{raw}");
            }
        }
    }
}

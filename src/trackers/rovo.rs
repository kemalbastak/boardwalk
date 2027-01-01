//! Jira for a user who signed in through the browser. Jira's own API doesn't accept that login, so
//! this asks Atlassian's MCP service (JSON-RPC over HTTP), one service session per bridge call.
//! Cards, moves and error texts are read by jira.rs. A reply without the expected data is an error,
//! never an empty result.

use std::cell::{Cell, RefCell};

use openidea_plugin::HttpRequest;
use serde_json::{Map, Value, json};

use super::jira::{self, FIELDS, KANBAN_JQL, MAX_PAGES, PAGE, SPEC};
use super::signin::{Renewal, Service, renew};
use super::{
    Browser, Failure, Grant, Move, Moved, Reply, Site, Tracker, adf, array, html, is_placeholder,
    outgoing, send, unexpected,
};

pub const BROWSER: Browser = Browser {
    service: Service {
        app: "Atlassian",
        metadata: "https://mcp.atlassian.com/.well-known/oauth-protected-resource/v2/mcp",
        resource: "https://mcp.atlassian.com/v2/mcp",
        hosts: &["auth.atlassian.com", "mcp.atlassian.com"],
        scopes: "read:me read:account offline_access read:jira:agent-interface write:jira:agent-interface",
    },
    access: "jira-access",
    refresh: "jira-refresh",
    help: "Opens Atlassian in your browser. Boardwalk asks to read and change Jira work items, nothing else. It moves a card only when you do.",
    sites,
    open: |auth, grant, board| Box::new(Rovo::new(auth, grant, board)),
};

/// The protocol version offered to the service; its reply names the one to use.
const PROTOCOL: &str = "2025-03-26";
const MAX_COMMENTS: usize = 20;
/// Characters shown of a text the service gives as its reason.
const MAX_REASON: usize = 300;

struct Rovo {
    /// The `Authorization` value: the real one while it is tested, the host's placeholder once stored.
    auth: String,
    grant: Grant,
    board: String,
    session: RefCell<Option<Session>>,
    /// The stored login is renewed at most once per bridge call.
    renewed: Cell<bool>,
    last_id: Cell<u64>,
}

/// What every request after the first one repeats.
struct Session {
    id: Option<String>,
    protocol: String,
}

fn odd() -> Failure {
    unexpected(SPEC.name)
}

/// The service answered, but not in a way that can be read. `send` marks such replies like this too.
fn unreadable() -> Failure {
    Failure {
        status: 200,
        ..odd()
    }
}

fn is_unreadable(f: &Failure) -> bool {
    (200..400).contains(&f.status)
}

/// A failure from before the tool was called or after it was refused. Without a success status it
/// can't be taken for an unreadable answer of the tool itself, which may have done its work.
fn not_called(f: Failure) -> Failure {
    let status = if is_unreadable(&f) { 0 } else { f.status };
    Failure { status, ..f }
}

impl Rovo {
    fn new(auth: String, grant: Grant, board: &str) -> Self {
        Self {
            auth,
            grant,
            board: board.to_owned(),
            session: RefCell::default(),
            renewed: Cell::default(),
            last_id: Cell::default(),
        }
    }

    /// Calls a tool. If the stored login has expired, it is renewed and the call is sent once more:
    /// a call answered with 401 wasn't carried out, so this can't move a card twice.
    fn call(&self, tool: &str, args: Value) -> Result<Value, Failure> {
        let first = self.attempt(tool, &args);
        let expired = matches!(&first, Err(f) if f.status == 401) && is_placeholder(&self.auth);
        if !expired || self.renewed.replace(true) {
            return first;
        }
        match renew(&BROWSER, &self.grant) {
            Err(Renewal::Failed(f)) => return Err(not_called(f)),
            // Refused: another IDE window may have used up the refresh token and stored a new login.
            Ok(()) | Err(Renewal::Refused) => {}
        }
        self.session.take();
        self.attempt(tool, &args)
    }

    fn attempt(&self, tool: &str, args: &Value) -> Result<Value, Failure> {
        if self.session.borrow().is_none() {
            let opened = self.open().map_err(not_called)?;
            self.session.replace(Some(opened));
        }
        let params = json!({ "name": tool, "arguments": args });
        let session = self.session.borrow();
        let (_, message) = self.ask(session.as_ref(), "tools/call", params)?;
        payload(&message)
    }

    fn open(&self) -> Result<Session, Failure> {
        let client = json!({ "name": "Boardwalk", "version": env!("CARGO_PKG_VERSION") });
        let params =
            json!({ "protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": client });
        let (reply, message) = self.ask(None, "initialize", params)?;
        if !message["error"].is_null() {
            return Err(refused(&message["error"]));
        }
        let own = |value: &str| outgoing(SPEC.name, value).map(str::to_owned);
        let id = reply
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("mcp-session-id"));
        let session = Session {
            id: id.map(|(_, id)| own(id)).transpose()?,
            protocol: own(message["result"]["protocolVersion"]
                .as_str()
                .ok_or_else(odd)?)?,
        };
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        match self.post(Some(&session), &ready) {
            // Only the status counts: this message has no answer.
            Err(f) if !is_unreadable(&f) => Err(f),
            _ => Ok(session),
        }
    }

    /// Sends a request; returns the reply and the message in it that answers the request.
    fn ask(
        &self,
        session: Option<&Session>,
        method: &str,
        params: Value,
    ) -> Result<(Reply, Value), Failure> {
        let id = self.last_id.get() + 1;
        self.last_id.set(id);
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let mut reply = self.post(session, &message)?;
        let answer = match reply.body.take() {
            // An event stream can carry other messages too, even requests that use the same id.
            Value::Array(all) => all
                .into_iter()
                .find(|m| m["id"] == id && m["method"].is_null())
                .ok_or_else(unreadable)?,
            only => only,
        };
        Ok((reply, answer))
    }

    fn post(&self, session: Option<&Session>, message: &Value) -> Result<Reply, Failure> {
        let mut req = HttpRequest {
            method: "POST".into(),
            url: BROWSER.service.resource.into(),
            ..Default::default()
        }
        .header("Authorization", &self.auth)
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json");
        if let Some(session) = session {
            if let Some(id) = &session.id {
                req = req.header("Mcp-Session-Id", id);
            }
            req = req.header("MCP-Protocol-Version", &session.protocol);
        }
        let body = message.to_string();
        req.body = Some(outgoing(SPEC.name, &body)?.into());
        send(SPEC.name, req, &[&self.auth], |body| {
            reason(body).or_else(|| reason(&body["error"]))
        })
    }

    fn read(&self, name: &str, inputs: Value, full: bool) -> Result<Value, Failure> {
        let mut args = json!({ "name": name, "cloudId": self.grant.cloud_id, "inputs": inputs });
        if full {
            args["view"] = "full".into();
        }
        self.call("executeRead", args)
    }

    fn write(&self, name: &str, inputs: Value) -> Result<Value, Failure> {
        let args = json!({ "name": name, "cloudId": self.grant.cloud_id, "inputs": inputs });
        self.call("executeWrite", args)
    }

    fn config(&self, board: u64) -> Result<Value, Failure> {
        let config = self.read("getJiraBoardConfig", json!({ "boardId": board }), false)?;
        list(&config["columnConfig"], "columns")?;
        Ok(config)
    }

    /// `true`: the limit was hit and the list is incomplete.
    fn cards(
        &self,
        board: u64,
        dataset: &str,
        jql: &str,
        out: &mut Vec<Value>,
    ) -> Result<bool, Failure> {
        let fields: Vec<&str> = FIELDS.split(',').collect();
        let mut inputs = json!({ "boardId": board, "dataset": dataset, "jql": jql, "fields": fields, "maxResults": PAGE });
        for _ in 0..MAX_PAGES {
            let page = self.read("getJiraBoardIssueData", inputs.clone(), true)?;
            let found = list(&page, "issues")?;
            if found.iter().any(|raw| !raw["key"].is_string()) {
                return Err(odd());
            }
            jira::add_cards(found, out);
            let next = page["nextPageToken"].as_str().unwrap_or("");
            match page["isLast"].as_bool() {
                Some(true) => return Ok(false),
                None if next.is_empty() => return Ok(false),
                // More cards are said to follow, but there is no way to get them.
                _ if next.is_empty() || inputs["nextPageToken"] == next => return Err(odd()),
                _ => inputs["nextPageToken"] = next.into(),
            }
        }
        Ok(true)
    }

    /// Newest first.
    fn comments(&self, key: &str) -> Result<Vec<Value>, Failure> {
        let mut args = json!({ "cloudId": self.grant.cloud_id, "issueIdOrKey": key, "maxResults": MAX_COMMENTS,
            "orderBy": "-created", "responseContentFormat": "markdown" });
        let mut found = self.call("listJiraIssueComments", args.clone())?;
        let all = list(&found, "comments")?;
        let at = |raw: Option<&Value>| {
            raw.and_then(|raw| raw["created"].as_str())
                .map(str::to_owned)
        };
        let total = found["total"].as_u64().unwrap_or(0);
        // The order asked for was ignored, so the newest ones are at the other end.
        if total > all.len() as u64 && at(all.first()) < at(all.last()) {
            args["startAt"] = total.saturating_sub(MAX_COMMENTS as u64).into();
            found = self.call("listJiraIssueComments", args)?;
        }
        let mut comments: Vec<Value> = list(&found, "comments")?
            .iter()
            .map(|c| json!({ "author": c["author"]["displayName"], "at": c["created"], "text": text(&c["body"], &[&found, c]) }))
            .collect();
        comments.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
        comments.truncate(MAX_COMMENTS);
        Ok(comments)
    }

    /// The status Jira reports for the card, `None` if it doesn't.
    fn status(&self, key: &str) -> Option<Moved> {
        let args = json!({ "cloudId": self.grant.cloud_id, "issueIdOrKey": key, "fields": ["status"], "view": "full" });
        let found = self.call("getJiraIssue", args).ok()?;
        let status = &card_in(&found).ok()?["fields"]["status"];
        let known = |value: &Value| value.as_str().filter(|v| !v.is_empty()).map(str::to_owned);
        Some(Moved {
            status_id: known(&status["id"])?,
            status: known(&status["name"])?,
            category: known(&status["statusCategory"]["key"]).unwrap_or_default(),
        })
    }

    fn full_card(&self, key: &str) -> Result<Value, Failure> {
        let args = json!({ "cloudId": self.grant.cloud_id, "issueIdOrKey": key, "view": "full", "responseContentFormat": "markdown" });
        self.call("getJiraIssue", args)
    }
}

impl Tracker for Rovo {
    fn name(&self) -> &'static str {
        SPEC.name
    }

    fn me(&self) -> Result<Value, Failure> {
        let me = self.call("atlassianUserInfo", json!({}))?;
        let id = ["accountId", "account_id"]
            .iter()
            .find_map(|key| me[*key].as_str())
            .ok_or_else(odd)?;
        Ok(json!({ "id": id, "name": me["name"] }))
    }

    fn boards(&self, query: &str) -> Result<Value, Failure> {
        let mut inputs = json!({ "maxResults": 50 });
        if !query.is_empty() {
            inputs["name"] = query.into();
        }
        let found = self.read("listJiraBoards", inputs, false)?;
        list(&found, "values")?
            .iter()
            .map(|b| Ok(json!({ "id": id_text(&b["id"])?, "name": b["name"], "project": b["location"]["projectKey"] })))
            .collect()
    }

    fn board(&self, id: &str) -> Result<Value, Failure> {
        let board = jira::board_number(id)?;
        let config = self.config(board)?;
        let active = json!({ "boardId": board, "state": "active" });
        let sprints = match self.read("listJiraBoardSprints", active, false) {
            Ok(found) => Some(list(&found, "values")?.to_vec()),
            Err(f) if f.status == 400 || f.message.contains("does not support sprints") => None,
            Err(f) => return Err(f),
        };
        let jql = match &sprints {
            Some(active) => sprint_jql(active)?,
            None => Some(KANBAN_JQL.to_owned()),
        };
        let mut issues = Vec::new();
        let truncated = match jql {
            Some(jql) => self.cards(board, "board", &jql, &mut issues)?,
            None => false,
        };
        let old = if sprints.is_some() { "" } else { KANBAN_JQL };
        // "board" means the cards in its sprints, which would leave the subtasks out again.
        let problem = jira::add_subtasks(&mut issues, old, |jql, out| {
            self.cards(board, "all", jql, out)
        })?;
        Ok(jira::loaded(&config, sprints.as_deref(), issues, truncated, problem))
    }

    fn issue(&self, key: &str) -> Result<Value, Failure> {
        let found = self.full_card(key)?;
        let raw = card_in(&found)?;
        let fields = &raw["fields"];
        let show = |body: &Value| text(body, &[&found, raw]);
        let acceptance = fields["customFields"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, _)| jira::is_acceptance(name))
            .map(|(_, field)| show(&field["value"]))
            .find(|text| !text.is_empty())
            .unwrap_or_default();
        let mut issue = jira::card(raw);
        issue["url"] = format!("https://{}/browse/{key}", self.grant.site).into();
        issue["description"] = show(&fields["description"]).into();
        issue["acceptance"] = acceptance.into();
        issue["comments"] = self.comments(key)?.into();
        issue["subtasks"] = jira::subtasks(fields);
        Ok(issue)
    }

    fn moves(&self, key: &str) -> Result<Vec<Move>, Failure> {
        let board = jira::board_number(&self.board)?;
        let inputs = json!({ "issueIdOrKey": key, "expand": "transitions.fields" });
        let found = self.read("listJiraIssueTransitions", inputs, false)?;
        let mut all = list(&found, "transitions")?.to_vec();
        let config = self.config(board)?;
        for to in all
            .iter_mut()
            .filter_map(|raw| raw.get_mut("to")?.as_object_mut())
        {
            // The service names the status a move leads to, but not its id.
            let id = aim(
                to.get("name").and_then(Value::as_str).unwrap_or(""),
                &config,
            );
            to.insert("id".into(), id.into());
        }
        Ok(all.iter().filter_map(jira::read_move).collect())
    }

    fn apply(&self, key: &str, to: &Move) -> Result<Moved, Failure> {
        let inputs = json!({ "issueIdOrKey": key, "transitionId": to.id });
        match self.write("transitionJiraIssue", inputs) {
            Err(f) if !is_unreadable(&f) => {
                return Err(jira::name_fields(f, |_| {
                    self.full_card(key)
                        .map_or(Value::Null, |found| field_names(&found))
                }));
            }
            // Anything but a refusal can mean that the card was moved; the card itself tells.
            _ => {}
        }
        self.status(key).ok_or_else(|| {
            let app = SPEC.name;
            Failure::new(format!(
                "The card was moved, but {app} didn't report its new status. Refresh the board."
            ))
        })
    }
}

/// The Jira sites the user can choose from.
fn sites(auth: &str) -> Result<Vec<Site>, Failure> {
    let nowhere = Grant {
        site: String::new(),
        cloud_id: String::new(),
        client_id: String::new(),
        token_url: String::new(),
        revoke_url: String::new(),
    };
    let found = Rovo::new(auth.to_owned(), nowhere, "")
        .call("getAccessibleAtlassianResources", json!({}))?;
    let mut sites: Vec<Site> = Vec::new();
    for site in list(&found, "resources")?.iter().filter_map(site) {
        if !sites.iter().any(|seen| seen.cloud_id == site.cloud_id) {
            sites.push(site);
        }
    }
    Ok(sites)
}

/// `None` for other products and for sites that can't be used.
fn site(raw: &Value) -> Option<Site> {
    if let Some(products) = raw["products"].as_array() {
        products.iter().find(|product| product["id"] == "jira")?;
    }
    let cloud_id = raw["cloudId"].as_str().or(raw["id"].as_str())?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    if !(1..=64).contains(&cloud_id.len()) || !cloud_id.bytes().all(plain) {
        return None;
    }
    let address = jira::site(raw["url"].as_str()?).ok()?;
    let name = raw["name"].as_str().filter(|name| !name.is_empty());
    let name = name.or_else(|| address.split('.').next())?.to_owned();
    Some(Site {
        cloud_id: cloud_id.to_owned(),
        name,
        address,
    })
}

/// The list a reply must hold under `key`.
fn list<'a>(found: &'a Value, key: &str) -> Result<&'a [Value], Failure> {
    found[key].as_array().map(Vec::as_slice).ok_or_else(odd)
}

fn id_text(id: &Value) -> Result<String, Failure> {
    match id {
        Value::String(id) if !id.is_empty() => Ok(id.clone()),
        Value::Number(id) => Ok(id.to_string()),
        _ => Err(odd()),
    }
}

/// The filter for the cards of the `active` sprints, `None` if there are none.
fn sprint_jql(active: &[Value]) -> Result<Option<String>, Failure> {
    let ids = active
        .iter()
        // Only a number: the id becomes part of a query.
        .map(|sprint| id_text(&sprint["id"])?.parse::<u64>().map_err(|_| odd()))
        .map(|id| id.map(|id| id.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((!ids.is_empty()).then(|| format!("sprint in ({})", ids.join(", "))))
}

/// The card in a reply of `getJiraIssue`, which holds it alone or as the first of a list.
fn card_in(found: &Value) -> Result<&Value, Failure> {
    [found, &found["issues"][0], &found["issues"]["nodes"][0]]
        .into_iter()
        .find(|raw| raw["fields"].is_object())
        .ok_or_else(odd)
}

/// Field id → the name the user knows it by.
fn field_names(found: &Value) -> Value {
    let fields = card_in(found)
        .ok()
        .and_then(|raw| raw["fields"]["customFields"].as_object());
    let named = |(name, field): (&String, &Value)| {
        Some((field["id"].as_str()?.to_owned(), name.as_str().into()))
    };
    fields
        .into_iter()
        .flatten()
        .filter_map(named)
        .collect::<Map<_, _>>()
        .into()
}

/// A description, comment or field value as text. `around`: the parts of the reply that may say
/// which format was used, because Markdown is asked for but not always sent.
fn text(body: &Value, around: &[&Value]) -> String {
    let is_html = |part: &&Value| {
        let format = part["appliedContentFormat"].as_str();
        format.is_some_and(|format| format.eq_ignore_ascii_case("html"))
    };
    match body {
        Value::String(html) if around.iter().any(is_html) => html::to_text(html),
        Value::Object(_) if body["type"] != "doc" => "[Content in Jira: unknown format]".into(),
        _ => adf::to_markdown(body),
    }
}

/// The id of the board's status named `status`, "" unless there is exactly one.
fn aim(status: &str, config: &Value) -> String {
    let wanted = status.to_lowercase();
    let mut ids: Vec<&str> = array(&config["columnConfig"]["columns"])
        .iter()
        .flat_map(|column| array(&column["statuses"]))
        .filter(|s| {
            s["name"]
                .as_str()
                .is_some_and(|name| name.to_lowercase() == wanted)
        })
        .filter_map(|s| s["id"].as_str())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    match ids[..] {
        [id] => id.to_owned(),
        _ => String::new(),
    }
}

/// The data in the answer to a tool call: JSON inside the text of its result. The service also
/// reports refusals there, with HTTP status 200.
fn payload(message: &Value) -> Result<Value, Failure> {
    if !message["error"].is_null() {
        return Err(refused(&message["error"]));
    }
    let result = &message["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or("");
    let parsed = serde_json::from_str::<Value>(text);
    let is_json = parsed.is_ok();
    let mut whole = parsed.unwrap_or_else(|_| text.into());
    let refusal = [&whole, &whole["data"]]
        .into_iter()
        .find(|part| !part["error"].is_null() && error_status(part) != 0);
    if let Some(refusal) = refusal {
        return Err(refused(refusal));
    }
    if result["isError"] == true {
        return Err(refused(&whole));
    }
    if !is_json {
        return Err(unreadable());
    }
    Ok(match whole.get_mut("data") {
        Some(data) => data.take(),
        None => whole,
    })
}

/// 0 if there is none.
fn error_status(refusal: &Value) -> u16 {
    let status = refusal["status"].as_u64().unwrap_or(0);
    u16::try_from(status)
        .ok()
        .filter(|status| *status >= 400)
        .unwrap_or(0)
}

fn refused(refusal: &Value) -> Failure {
    let (status, detail) = (error_status(refusal), reason(refusal));
    if status == 0 && detail.is_none() {
        return odd();
    }
    Failure {
        status,
        message: super::refusal(SPEC.name, status, detail),
        body: refusal["upstreamErrors"].clone(),
    }
}

/// Why the service refused: Jira's own errors, its list of problems, or its message.
fn reason(refusal: &Value) -> Option<String> {
    let problems: Vec<&str> = array(&refusal["problems"])
        .iter()
        .filter_map(|problem| problem["reason"].as_str())
        .collect();
    jira::explain(&refusal["upstreamErrors"], &str::to_owned).or_else(|| {
        [
            problems.join(" ").as_str(),
            refusal["message"].as_str().unwrap_or(""),
            refusal.as_str().unwrap_or(""),
        ]
        .into_iter()
        .map(str::trim)
        .find(|text| !text.is_empty())
        .map(|text| text.chars().take(MAX_REASON).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(text: &str, failed: bool) -> Result<Value, (u16, String, Value)> {
        let message = json!({ "id": 1, "result": { "isError": failed, "content": [{ "type": "text", "text": text }] } });
        payload(&message).map_err(|f| (f.status, f.message, f.body))
    }

    #[test]
    fn payloads_are_read_or_refused() {
        for value in [
            json!({ "a": 1 }),
            json!([1]),
            json!({ "status": 400 }),
            json!({ "error": null, "status": 400 }),
        ] {
            assert_eq!(read(&value.to_string(), false), Ok(value.clone()));
            let wrapped = json!({ "data": value }).to_string();
            assert_eq!(read(&wrapped, false), Ok(value), "{wrapped}");
        }

        let upstream = json!({ "errorMessages": ["No."], "errors": { "a": "b" } });
        let refused = |status: u16, more: Value| {
            let mut refusal = json!({ "error": "REFUSED", "status": status });
            refusal
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            refusal
        };
        let (none, long) = (Value::Null, "x".repeat(500));
        let cut = format!("Jira: {}", "x".repeat(300));
        for (refusal, status, message, body) in [
            (
                refused(
                    400,
                    json!({ "message": "m", "problems": [{ "reason": "p" }], "upstreamErrors": upstream }),
                ),
                400,
                "Jira: No. a: b",
                &upstream,
            ),
            (
                refused(
                    409,
                    json!({ "message": "m", "problems": [{ "reason": "p" }, {}, { "reason": "q" }] }),
                ),
                409,
                "Jira: p q",
                &none,
            ),
            (
                refused(400, json!({ "message": "m" })),
                400,
                "Jira: m",
                &none,
            ),
            (refused(400, json!({ "message": long })), 400, &cut, &none),
            (
                refused(404, json!({})),
                404,
                "Not found in Jira, or you don't have permission to see it.",
                &none,
            ),
            (
                refused(401, json!({ "message": "m" })),
                401,
                "Jira rejected the sign-in. Check your credentials.",
                &none,
            ),
        ] {
            for text in [refusal.to_string(), json!({ "data": refusal }).to_string()] {
                for failed in [false, true] {
                    let expected = Err((status, message.to_owned(), body.clone()));
                    assert_eq!(read(&text, failed), expected, "{text}");
                }
            }
        }

        let odd = "Jira sent an unexpected response.";
        for (text, message) in [
            ("Plain", "Jira: Plain"),
            (long.as_str(), cut.as_str()),
            ("{\"message\":\"m\"}", "Jira: m"),
            ("{}", odd),
            ("", odd),
        ] {
            assert_eq!(
                read(text, true),
                Err((0, message.to_owned(), Value::Null)),
                "{text}"
            );
        }
        let error = json!({ "id": 1, "error": { "code": -32602, "message": "Unknown tool" } });
        assert_eq!(
            payload(&error).map_err(|f| (f.status, f.message)),
            Err((0, "Jira: Unknown tool".into()))
        );
        for message in [
            read("<html>", false).unwrap_err().1,
            payload(&json!({})).err().unwrap().message,
        ] {
            assert_eq!(message, odd);
        }
    }

    #[test]
    fn aim_needs_exactly_one_status() {
        let config = json!({ "columnConfig": { "columns": [
            { "statuses": [{ "id": "1", "name": "To Do" }, { "id": "2", "name": "Yapılıyor" }] },
            { "statuses": [{ "id": "3", "name": "Done" }, { "id": "4", "name": "done" }, { "id": "1", "name": "TO DO" }] }] } });
        for (status, id) in [
            ("To Do", "1"),
            ("to do", "1"),
            ("YAPıLıYOR", "2"),
            ("Done", ""),
            ("Review", ""),
            ("", ""),
        ] {
            assert_eq!(aim(status, &config), id, "{status}");
        }
        assert_eq!(aim("To Do", &json!({})), "");
    }
}

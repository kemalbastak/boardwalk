//! Jira Cloud. Card lists are read from `/rest/software/1.0` with `nextPageToken`:
//! their `/rest/agile/1.0` counterparts stop working on 30 January 2027 (CHANGE-3193).
//! Board, sprint and column data are still under `/rest/agile/1.0`.

use base64::{Engine, prelude::BASE64_STANDARD};
use openidea_plugin::Error;
use serde_json::{Map, Value, json};

use super::{
    Failure, Field, Login, Move, Moved, Spec, Tracker, adf, array, outgoing, request, rovo,
};

pub(super) const FIELDS: &str = "summary,status,assignee,priority,issuetype,updated,labels,parent";
pub(super) const PAGE: usize = 100;
pub(super) const MAX_PAGES: usize = 10;
/// The cards of a board without sprints: old finished ones would only fill it up.
pub(super) const KANBAN_JQL: &str = "statusCategory != Done OR updated >= -14d";
/// Parents named in one query, which goes into an address.
const MAX_PARENTS: usize = 200;
/// Refused fields named in one message.
const MAX_REFUSED: usize = 20;

pub const SPEC: Spec = Spec {
    id: "jira",
    name: "Jira",
    secret: "jira-auth",
    fields: &[
        Field { id: "site", label: "Jira address", kind: "text", placeholder: "your-company.atlassian.net" },
        Field { id: "email", label: "Email", kind: "email", placeholder: "" },
        Field { id: "token", label: "API token", kind: "password", placeholder: "" },
    ],
    help: "Create the token at id.atlassian.com > Security > API tokens with “Create API token”.",
    login,
    open: |login| Box::new(Jira { login }),
    browser: Some(rovo::BROWSER),
};

struct Jira {
    login: Login,
}

fn login(form: &dyn Fn(&str) -> String) -> Result<Login, Error> {
    let (site, email, token) = (site(&form("site"))?, form("email"), form("token"));
    if email.is_empty() || email.contains(':') || token.is_empty() {
        return Err("An email and an API token are required.".into());
    }
    Ok(Login { site, secret: format!("Basic {}", BASE64_STANDARD.encode(format!("{email}:{token}"))) })
}

/// `https://Acme.atlassian.net/jira/…` → `acme.atlassian.net`; refuses any other address.
pub fn site(raw: &str) -> Result<String, Error> {
    let host = raw.trim().trim_start_matches("https://").split('/').next().unwrap_or("").to_ascii_lowercase();
    let name = host.strip_suffix(".atlassian.net").unwrap_or("");
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("The Jira address must look like your-company.atlassian.net.".into());
    }
    Ok(host)
}

pub(super) fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

impl Jira {
    fn send(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, Failure> {
        request(
            &SPEC,
            &self.login.secret,
            method,
            format!("https://{}{path}", self.login.site),
            body,
            reason,
        )
    }

    fn get(&self, path: &str) -> Result<Value, Failure> {
        self.send("GET", path, None)
    }

    /// `true`: the limit was hit and the list is incomplete.
    fn issues(&self, path: &str, jql: &str, out: &mut Vec<Value>) -> Result<bool, Failure> {
        let mut token = String::new();
        for _ in 0..MAX_PAGES {
            let mut url = format!("{path}?maxResults={PAGE}&fields={FIELDS}");
            if !jql.is_empty() {
                url.push_str(&format!("&jql={}", encode(jql)));
            }
            if !token.is_empty() {
                let token = encode(outgoing(SPEC.name, &token)?);
                url.push_str(&format!("&nextPageToken={token}"));
            }
            let page = self.get(&url)?;
            add_cards(array(&page["issues"]), out);
            match page["nextPageToken"].as_str() {
                Some(next) if !next.is_empty() && next != token && page["isLast"] != true => token = next.into(),
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}

impl Tracker for Jira {
    fn name(&self) -> &'static str {
        SPEC.name
    }

    fn me(&self) -> Result<Value, Failure> {
        let me = self.get("/rest/api/3/myself")?;
        Ok(json!({ "id": me["accountId"], "name": me["displayName"] }))
    }

    fn boards(&self, query: &str) -> Result<Value, Failure> {
        let name = encode(outgoing(SPEC.name, query)?);
        let found = self.get(&format!("/rest/agile/1.0/board?maxResults=50&name={name}"))?;
        Ok(found["values"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|b| json!({ "id": b["id"].to_string(), "name": b["name"], "project": b["location"]["projectKey"] }))
            .collect())
    }

    fn board(&self, id: &str) -> Result<Value, Failure> {
        let id = board_number(id)?;
        let config = self.get(&format!("/rest/agile/1.0/board/{id}/configuration"))?;
        // Kanban boards and boards without sprints answer this call with 400.
        let sprints = match self.get(&format!("/rest/agile/1.0/board/{id}/sprint?state=active")) {
            Ok(found) => Some(found["values"].as_array().cloned().unwrap_or_default()),
            Err(f) if f.status == 400 => None,
            Err(f) => return Err(f),
        };
        let (mut issues, mut truncated) = (Vec::new(), false);
        match &sprints {
            Some(list) => {
                for sprint in list.iter().filter_map(|s| s["id"].as_u64()) {
                    truncated |= self.issues(&format!("/rest/software/1.0/board/{id}/sprint/{sprint}/issue"), "", &mut issues)?;
                }
            }
            None => {
                truncated = self.issues(
                    &format!("/rest/software/1.0/board/{id}/issue"),
                    KANBAN_JQL,
                    &mut issues,
                )?;
            }
        }
        let old = if sprints.is_some() { "" } else { KANBAN_JQL };
        let problem = add_subtasks(&mut issues, old, |jql, out| {
            self.issues("/rest/api/3/search/jql", jql, out)
        })?;
        Ok(loaded(&config, sprints.as_deref(), issues, truncated, problem))
    }

    fn issue(&self, key: &str) -> Result<Value, Failure> {
        let raw = self.get(&format!("/rest/api/3/issue/{}?expand=names", encode(key)))?;
        let mut issue = card(&raw);
        let fields = &raw["fields"];
        // Without a field of their own the acceptance criteria are in the description.
        let acceptance = raw["names"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, name)| is_acceptance(name.as_str().unwrap_or("")))
            .map(|(id, _)| adf::to_markdown(&fields[id]))
            .find(|text| !text.is_empty())
            .unwrap_or_default();
        let comments: Vec<Value> = fields["comment"]["comments"]
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .take(20)
            .map(|c| json!({ "author": c["author"]["displayName"], "at": c["created"], "text": adf::to_markdown(&c["body"]) }))
            .collect();
        issue["url"] = format!("https://{}/browse/{key}", self.login.site).into();
        issue["description"] = adf::to_markdown(&fields["description"]).into();
        issue["acceptance"] = acceptance.into();
        issue["comments"] = comments.into();
        issue["subtasks"] = subtasks(fields);
        Ok(issue)
    }

    fn moves(&self, key: &str) -> Result<Vec<Move>, Failure> {
        let raw = self.get(&format!("/rest/api/3/issue/{}/transitions?expand=transitions.fields", encode(key)))?;
        Ok(array(&raw["transitions"]).iter().filter_map(read_move).collect())
    }

    fn apply(&self, key: &str, to: &Move) -> Result<Moved, Failure> {
        let id = outgoing(SPEC.name, &to.id)?;
        self.send(
            "POST",
            &format!("/rest/api/3/issue/{}/transitions", encode(key)),
            Some(json!({ "transition": { "id": id } })),
        )
        .map(|_| Moved::from(to))
        .map_err(|failure| {
            name_fields(failure, |errors| {
                self.get(&names_path(key, errors))
                    .map_or(Value::Null, |found| found["names"].clone())
            })
        })
    }
}

/// The number of a chosen board, which goes into addresses and tool inputs.
pub(super) fn board_number(id: &str) -> Result<u64, Failure> {
    let digits = id.bytes().all(|b| b.is_ascii_digit());
    let number = digits.then(|| id.parse().ok()).flatten();
    number.ok_or_else(|| Failure::new("Choose the board again."))
}

/// `sprints`: the active ones, `None` if the board has no sprints.
pub(super) fn loaded(
    config: &Value,
    sprints: Option<&[Value]>,
    issues: Vec<Value>,
    truncated: bool,
    problem: Option<String>,
) -> Value {
    let columns: Vec<Value> = array(&config["columnConfig"]["columns"])
        .iter()
        .map(|c| {
            let statuses: Vec<&Value> = array(&c["statuses"]).iter().map(|s| &s["id"]).collect();
            json!({ "name": c["name"], "statuses": statuses })
        })
        .collect();
    let names: Vec<&str> = sprints
        .into_iter()
        .flatten()
        .filter_map(|s| s["name"].as_str())
        .collect();
    json!({ "columns": columns, "sprint": names.join(", "), "usesSprints": sprints.is_some(), "issues": issues,
        "truncated": truncated, "subtasksProblem": problem })
}

/// Sprints of a team-managed project don't list their subtasks
/// (https://jira.atlassian.com/browse/JRACLOUD-90892), so these are asked for by parent.
/// `ask` is `issues` of the connection. Returns why some may be missing.
pub(super) fn add_subtasks(
    cards: &mut Vec<Value>,
    filter: &str,
    mut ask: impl FnMut(&str, &mut Vec<Value>) -> Result<bool, Failure>,
) -> Result<Option<String>, Failure> {
    let plain = |key: &&str| {
        key.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let parents: Vec<String> = cards
        .iter()
        .filter_map(|card| card["key"].as_str())
        .filter(plain)
        .map(|key| format!("\"{key}\""))
        .collect();
    for some in parents.chunks(MAX_PARENTS) {
        let mut jql = format!(
            "parent in ({}) AND issuetype in subTaskIssueTypes()",
            some.join(", ")
        );
        if !filter.is_empty() {
            jql.push_str(&format!(" AND ({filter})"));
        }
        match ask(&jql, cards) {
            Ok(false) => {}
            Ok(true) => return Ok(Some("There are too many.".into())),
            Err(f) if f.status == 401 => return Err(f),
            Err(f) => return Ok(Some(f.message)),
        }
    }
    Ok(None)
}

/// Adds the cards that `out` doesn't have yet.
pub(super) fn add_cards(raws: &[Value], out: &mut Vec<Value>) {
    for raw in raws {
        if !out.iter().any(|seen| seen["key"] == raw["key"]) {
            out.push(card(raw));
        }
    }
}

/// If acceptance criteria have a field of their own, only its name tells.
pub(super) fn is_acceptance(field: &str) -> bool {
    let name = field.to_lowercase();
    name.contains("acceptance criteria") || name.contains("kabul kriter")
}

/// Jira names refused fields by id, such as `customfield_10010`; `names` looks up what the user
/// calls them, id → name.
pub(super) fn name_fields(
    failure: Failure,
    names: impl FnOnce(&Map<String, Value>) -> Value,
) -> Failure {
    // These two have a message of their own, and another request wouldn't get through.
    if matches!(failure.status, 401 | 429) {
        return failure;
    }
    let Some(errors) = failure.body["errors"]
        .as_object()
        .filter(|errors| !errors.is_empty())
    else {
        return failure;
    };
    let names = names(errors);
    match explain(&failure.body, &|id| {
        names[id].as_str().unwrap_or(id).to_owned()
    }) {
        Some(why) => Failure {
            message: format!("{}: {why}", SPEC.name),
            ..failure
        },
        None => failure,
    }
}

pub(super) fn read_move(raw: &Value) -> Option<Move> {
    let required = raw["fields"]
        .as_object()
        .into_iter()
        .flat_map(|fields| fields.values())
        .filter(|f| f["required"] == true && f["hasDefaultValue"] != true)
        .filter_map(|f| f["name"].as_str().map(str::to_owned))
        .collect();
    Some(Move {
        id: raw["id"].as_str()?.into(),
        status_id: raw["to"]["id"].as_str()?.into(),
        status: raw["to"]["name"].as_str()?.into(),
        category: raw["to"]["statusCategory"]["key"].as_str().unwrap_or("").into(),
        required,
    })
}

pub(super) fn card(raw: &Value) -> Value {
    let f = &raw["fields"];
    json!({
        "key": raw["key"], "summary": f["summary"], "type": f["issuetype"]["name"], "priority": f["priority"]["name"],
        "statusId": f["status"]["id"], "status": f["status"]["name"], "category": f["status"]["statusCategory"]["key"],
        "updated": f["updated"], "labels": f["labels"], "parent": f["parent"]["fields"]["summary"],
        "parentKey": f["parent"]["key"],
        "assignee": f["assignee"]["displayName"], "assigneeId": f["assignee"]["accountId"],
    })
}

/// Jira lists sub-tasks only, not the cards of an epic.
pub(super) fn subtasks(fields: &Value) -> Value {
    array(&fields["subtasks"])
        .iter()
        .filter(|raw| raw["key"].is_string())
        .map(card)
        .collect()
}

fn reason(body: &Value) -> Option<String> {
    explain(body, &str::to_owned)
}

/// The limits apply to each part, so a long text never cuts off the fields after it.
pub(super) fn explain(body: &Value, name: &dyn Fn(&str) -> String) -> Option<String> {
    let general = array(&body["errorMessages"])
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let mut parts: Vec<String> = Vec::new();
    if !general.is_empty() {
        parts.push(general.chars().take(300).collect());
    }
    for (id, text) in body["errors"]
        .as_object()
        .into_iter()
        .flatten()
        .take(MAX_REFUSED)
    {
        if let Some(text) = text.as_str() {
            parts.push(format!(
                "{}: {}",
                name(id),
                text.chars().take(120).collect::<String>()
            ));
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn names_path(key: &str, errors: &Map<String, Value>) -> String {
    let ids: Vec<String> = errors
        .keys()
        .take(MAX_REFUSED)
        .map(|id| encode(id))
        .collect();
    format!(
        "/rest/api/3/issue/{}?fields={}&expand=names",
        encode(key),
        ids.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_errors_keep_every_field_name() {
        let mut errors: Map<String, Value> = (10..34)
            .map(|i| (format!("field_{i}"), "y".repeat(500).into()))
            .collect();
        errors.insert("a&b#c".into(), "y".repeat(500).into());
        let body = json!({ "errorMessages": ["x".repeat(500)], "errors": errors });

        let text = explain(&body, &|id| format!("<{id}>")).unwrap();
        let mut expected = vec!["x".repeat(300), format!("<a&b#c>: {}", "y".repeat(120))];
        expected.extend((10..29).map(|i| format!("<field_{i}>: {}", "y".repeat(120))));
        assert_eq!(text, expected.join(" "));

        let path = names_path("APP-7", &errors);
        assert!(
            path.starts_with("/rest/api/3/issue/APP-7?fields=a%26b%23c,field_10,")
                && path.ends_with(",field_28&expand=names"),
            "{path}"
        );
    }
}

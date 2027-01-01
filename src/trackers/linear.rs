//! Linear. A team is a board, its workflow states are the columns, the active cycle is the sprint.

use openidea_plugin::Error;
use serde_json::{Value, json};

use super::{Failure, Field, Login, Move, Moved, Spec, Tracker, array, outgoing, request};

const URL: &str = "https://api.linear.app/graphql";
const MAX_PAGES: usize = 20;

pub const SPEC: Spec = Spec {
    id: "linear",
    name: "Linear",
    secret: "linear-auth",
    fields: &[Field { id: "token", label: "API key", kind: "password", placeholder: "lin_api_…" }],
    help: "Create a personal API key in Linear under Settings > Security & access. It needs read and write access.",
    login,
    open: |login| Box::new(Linear { login }),
    browser: None,
};

// Personal keys go in the header as they are, without “Bearer”.
fn login(form: &dyn Fn(&str) -> String) -> Result<Login, Error> {
    let token = form("token");
    if token.is_empty() {
        return Err("An API key is required.".into());
    }
    // The host fills in `{{secret:…}}` in headers, so a key must not hold braces.
    if !token
        .chars()
        .all(|c| c.is_ascii_graphic() && c != '{' && c != '}')
    {
        return Err("That doesn't look like a Linear API key.".into());
    }
    Ok(Login {
        site: String::new(),
        secret: token,
    })
}

pub const ME: &str = "query Me { viewer { id displayName } }";
pub const TEAMS: &str = "query Teams($filter: TeamFilter) { teams(first: 50, filter: $filter) { nodes { id name key } } }";
pub const TEAM: &str = "query Team($id: String!) { team(id: $id) { activeCycle { id name number } \
    states(first: 100) { nodes { id name type position } } } }";
pub const CARDS: &str = "query Cards($filter: IssueFilter, $after: String) { issues(first: 50, after: $after, filter: $filter) { \
    pageInfo { hasNextPage endCursor } nodes { identifier title priority priorityLabel updatedAt \
    state { id name type } assignee { id displayName } parent { identifier title } project { name } labels(first: 5) { nodes { name } } } } }";
pub const CARD: &str = "query Card($id: String!) { issue(id: $id) { identifier title url description priority priorityLabel updatedAt \
    state { id name type } assignee { id displayName } parent { identifier title } project { name } labels(first: 20) { nodes { name } } \
    children(first: 50) { nodes { identifier title state { id name type } } } \
    comments(first: 20) { nodes { body createdAt user { displayName } } } } }";
pub const STATES: &str = "query States($id: String!) { issue(id: $id) { team { states(first: 100) { nodes { id name type position } } } } }";
pub const MOVE: &str = "mutation Move($id: String!, $state: String!) { issueUpdate(id: $id, input: { stateId: $state }) { success } }";

struct Linear {
    login: Login,
}

impl Linear {
    fn query(&self, query: &str, variables: Value) -> Result<Value, Failure> {
        outgoing(SPEC.name, &variables.to_string())?;
        let mut body = request(
            &SPEC,
            &self.login.secret,
            "POST",
            URL.into(),
            Some(json!({ "query": query, "variables": variables })),
            reason,
        )?;
        // GraphQL reports errors with a 200 as well.
        match reason(&body) {
            Some(why) => Err(Failure::new(format!("Linear: {why}"))),
            None => Ok(body["data"].take()),
        }
    }
}

impl Tracker for Linear {
    fn name(&self) -> &'static str {
        SPEC.name
    }

    fn me(&self) -> Result<Value, Failure> {
        let data = self.query(ME, json!({}))?;
        Ok(json!({ "id": data["viewer"]["id"], "name": data["viewer"]["displayName"] }))
    }

    fn boards(&self, query: &str) -> Result<Value, Failure> {
        let filter = if query.is_empty() { json!({}) } else { json!({ "name": { "containsIgnoreCase": query } }) };
        let data = self.query(TEAMS, json!({ "filter": filter }))?;
        Ok(array(&data["teams"]["nodes"]).iter().map(|t| json!({ "id": t["id"], "name": t["name"], "project": t["key"] })).collect())
    }

    fn board(&self, id: &str) -> Result<Value, Failure> {
        let mut data = self.query(TEAM, json!({ "id": id }))?;
        let team = data["team"].take();
        let cycle = &team["activeCycle"];
        let team_is = json!({ "id": { "eq": id } });
        let filter = match cycle["id"].as_str() {
            Some(cycle) => json!({ "team": team_is, "cycle": { "id": { "eq": cycle } } }),
            None => json!({ "team": team_is, "or": [
                { "state": { "type": { "nin": ["completed", "canceled", "duplicate"] } } },
                { "updatedAt": { "gt": "-P2W" } },
            ] }),
        };

        let (mut issues, mut after, mut truncated) = (Vec::new(), Value::Null, true);
        for _ in 0..MAX_PAGES {
            let data = self.query(CARDS, json!({ "filter": filter, "after": after }))?;
            issues.extend(array(&data["issues"]["nodes"]).iter().map(card));
            let page = &data["issues"]["pageInfo"];
            if page["hasNextPage"] != true || page["endCursor"].is_null() {
                truncated = false;
                break;
            }
            after = page["endCursor"].clone();
        }

        // Backlog, triage and cancelled only take up space while they hold cards.
        let columns: Vec<Value> = sorted(&team["states"]["nodes"])
            .into_iter()
            .filter(|s| matches!(s["type"].as_str(), Some("unstarted" | "started" | "completed")) || issues.iter().any(|i| i["statusId"] == s["id"]))
            .map(|s| json!({ "name": s["name"], "statuses": [s["id"]] }))
            .collect();
        let sprint = match (cycle["name"].as_str(), cycle["number"].as_f64()) {
            (Some(name), _) if !name.is_empty() => name.to_owned(),
            (_, Some(number)) => format!("Cycle {number}"),
            _ => String::new(),
        };
        Ok(json!({ "columns": columns, "sprint": sprint, "usesSprints": !cycle.is_null(), "issues": issues, "truncated": truncated }))
    }

    fn issue(&self, key: &str) -> Result<Value, Failure> {
        let data = self.query(CARD, json!({ "id": key }))?;
        let raw = &data["issue"];
        let mut comments: Vec<Value> = array(&raw["comments"]["nodes"])
            .iter()
            .map(|c| json!({ "author": c["user"]["displayName"].as_str().unwrap_or("Integration"), "at": c["createdAt"], "text": c["body"] }))
            .collect();
        // ISO dates in UTC sort as text.
        comments.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
        let mut issue = card(raw);
        issue["url"] = raw["url"].clone();
        issue["description"] = raw["description"].as_str().unwrap_or("").trim().into();
        // Linear has no such field: the criteria are part of the description.
        issue["acceptance"] = "".into();
        issue["comments"] = comments.into();
        issue["subtasks"] = array(&raw["children"]["nodes"]).iter().map(card).collect();
        Ok(issue)
    }

    fn moves(&self, key: &str) -> Result<Vec<Move>, Failure> {
        let data = self.query(STATES, json!({ "id": key }))?;
        let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
        Ok(sorted(&data["issue"]["team"]["states"]["nodes"])
            .into_iter()
            .map(|s| Move { id: text(&s["id"]), status_id: text(&s["id"]), status: text(&s["name"]), category: category(&s["type"]).into(), required: vec![] })
            .collect())
    }

    fn apply(&self, key: &str, to: &Move) -> Result<Moved, Failure> {
        let data = self.query(MOVE, json!({ "id": key, "state": to.id }))?;
        if data["issueUpdate"]["success"] == true { Ok(to.into()) } else { Err(Failure::new("Linear didn't move the card.")) }
    }
}

fn category(kind: &Value) -> &'static str {
    match kind.as_str().unwrap_or("") {
        "started" => "indeterminate",
        "completed" | "canceled" | "duplicate" => "done",
        _ => "new",
    }
}

/// States in the order Linear shows them: by type, then by position.
fn sorted(states: &Value) -> Vec<&Value> {
    let rank = |s: &Value| ["triage", "backlog", "unstarted", "started", "completed", "canceled"].iter().position(|t| s["type"] == *t).unwrap_or(9);
    let mut all: Vec<&Value> = array(states).iter().collect();
    all.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a["position"].as_f64().unwrap_or(0.0).total_cmp(&b["position"].as_f64().unwrap_or(0.0))));
    all
}

fn card(raw: &Value) -> Value {
    let labels: Vec<&Value> = array(&raw["labels"]["nodes"]).iter().map(|l| &l["name"]).collect();
    // Linear has no card types; a label usually says “Bug” or “Feature”.
    let kind = labels.iter().find(|l| matches!(l.as_str().map(str::to_lowercase).as_deref(), Some("bug" | "feature"))).copied();
    json!({
        "key": raw["identifier"], "summary": raw["title"], "type": kind.cloned().unwrap_or("Task".into()),
        // 0 is “No priority”.
        "priority": if raw["priority"].as_f64().unwrap_or(0.0) == 0.0 { Value::Null } else { raw["priorityLabel"].clone() },
        "statusId": raw["state"]["id"], "status": raw["state"]["name"], "category": category(&raw["state"]["type"]),
        "assignee": raw["assignee"]["displayName"], "assigneeId": raw["assignee"]["id"], "updated": raw["updatedAt"], "labels": labels,
        "parent": if raw["parent"].is_null() { &raw["project"]["name"] } else { &raw["parent"]["title"] },
        "parentKey": raw["parent"]["identifier"],
    })
}

fn reason(body: &Value) -> Option<String> {
    let first = body["errors"].as_array()?.first()?;
    let text = first["extensions"]["userPresentableMessage"].as_str().or(first["message"].as_str()).unwrap_or("unknown error");
    Some(text.chars().take(300).collect())
}

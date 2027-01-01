use super::*;
use crate::trackers::Grant;
use crate::trackers::signin::Tokens;
use openidea_plugin::host;

const SERVICE: &str = "https://mcp.atlassian.com/v2/mcp";
const TOKEN_URL: &str = "https://auth.atlassian.com/oauth/token";
const REVOKE_URL: &str = "https://auth.atlassian.com/oauth/revoke";
const ACCESS: &str = "invented-access-token/1+a=";
const REFRESH: &str = "invented-refresh-token/1+r=";
const LINEAR_KEY: &str = "invented-linear-key";
const PLACEHOLDER: &str = "{{secret:linear-auth}}";
const UNEXPECTED: &str = "Jira sent an unexpected response.";
const REJECTED: &str = "Jira rejected the sign-in. Check your credentials.";
const LIMITED: &str = "Jira's rate limit was reached. Wait a moment and try again.";
const M7: &str = "The card was moved, but Jira didn't report its new status. Refresh the board.";

type Fetched = Result<HttpResponse, openidea_plugin::Error>;

/// One answer of the service to a tool call.
#[derive(Clone)]
enum Say {
    /// `{ data }`, as `executeRead` and `executeWrite` wrap it.
    Data(Value),
    /// The text of the result as it is.
    Text(String),
    /// A result with `isError`.
    Failed(String),
    /// A JSON-RPC error with this message.
    Error(String),
    Http(u16, Value),
    Offline,
}

fn http(status: u16, body: &Value) -> Fetched {
    Ok(HttpResponse {
        status,
        headers: vec![],
        body: if body.is_null() {
            vec![]
        } else {
            body.to_string().into_bytes()
        },
    })
}

fn offline() -> Fetched {
    Err(openidea_plugin::Error::Failed("offline".into()))
}

fn sent(r: &HttpRequest) -> Value {
    serde_json::from_slice(r.body.as_ref().unwrap()).unwrap()
}

/// The tool a request calls and its inputs, whichever way it is called.
fn asked(r: &HttpRequest) -> Option<(String, Value)> {
    if r.url != SERVICE {
        return None;
    }
    let message = sent(r);
    if message["method"] != "tools/call" {
        return None;
    }
    let (tool, args) = (&message["params"]["name"], &message["params"]["arguments"]);
    let name = |v: &Value| v.as_str().unwrap().to_owned();
    if tool == "executeRead" || tool == "executeWrite" {
        let writes = args["name"] == "transitionJiraIssue";
        assert_eq!(tool == "executeWrite", writes, "{message}");
        assert_eq!(args["cloudId"], "cloud-1", "{message}");
        let mut inputs = args["inputs"].clone();
        if !args["view"].is_null() {
            inputs["view"] = args["view"].clone();
        }
        return Some((name(&args["name"]), inputs));
    }
    let mut inputs = args.clone();
    let site = inputs.as_object_mut().unwrap().remove("cloudId");
    let free = tool == "getAccessibleAtlassianResources" || tool == "atlassianUserInfo";
    assert_eq!(site, (!free).then(|| "cloud-1".into()), "{message}");
    Some((name(tool), inputs))
}

/// The JSON-RPC message that says `say` to the request `id`.
fn message(id: &Value, say: &Say) -> Value {
    let result = |text: String, failed: bool| json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": failed, "content": [{ "type": "text", "text": text }] } });
    match say {
        Say::Data(data) => result(json!({ "data": data }).to_string(), false),
        Say::Text(text) => result(text.clone(), false),
        Say::Failed(text) => result(text.clone(), true),
        Say::Error(text) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": text } })
        }
        Say::Http(..) | Say::Offline => unreachable!(),
    }
}

/// What the service answers; `answer` gets the tool and its inputs.
fn speak(r: &HttpRequest, answer: &dyn Fn(&str, &Value) -> Say) -> Fetched {
    assert_eq!(r.url, SERVICE);
    assert_eq!(r.headers[0].0, "Authorization");
    let header = |name: &str| {
        let found = r.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    };
    assert_eq!(
        header("Accept"),
        Some("application/json, text/event-stream")
    );
    let message_in = sent(r);
    if message_in["method"] == "initialize" {
        assert_eq!(message_in["params"]["protocolVersion"], "2025-03-26");
        assert!(message_in["params"]["clientInfo"]["name"].is_string());
        assert_eq!(
            (header("Mcp-Session-Id"), header("MCP-Protocol-Version")),
            (None, None)
        );
        let body = json!({ "jsonrpc": "2.0", "id": message_in["id"], "result": { "protocolVersion": "2025-06-18" } });
        let mut reply = http(200, &body)?;
        reply.headers = vec![("mcp-session-id".into(), "session-1".into())];
        return Ok(reply);
    }
    assert_eq!(
        (header("Mcp-Session-Id"), header("MCP-Protocol-Version")),
        (Some("session-1"), Some("2025-06-18"))
    );
    if message_in["method"] == "notifications/initialized" {
        assert!(message_in.get("id").is_none());
        return http(202, &Value::Null);
    }
    let (tool, inputs) = asked(r).unwrap();
    match answer(&tool, &inputs) {
        Say::Http(status, body) => http(status, &body),
        Say::Offline => offline(),
        say => http(200, &message(&message_in["id"], &say)),
    }
}

/// Fields that both ways send in the same shape.
fn fields(n: usize) -> Value {
    json!({ "summary": format!("Card {n}"), "issuetype": { "name": "Bug" }, "priority": { "name": "High" },
        "status": { "id": "1", "name": "To Do", "statusCategory": { "key": "new" } },
        "updated": "2026-12-30T10:00:00.000+0300", "labels": ["web"], "parent": { "fields": { "summary": "Epic" } },
        "assignee": { "displayName": "Ada", "accountId": "u1" } })
}

fn card(n: usize) -> Value {
    json!({ "key": format!("APP-{n}"), "fields": fields(n) })
}

const SUBTASKS: &str =
    r#"parent in ("APP-7", "APP-8") AND issuetype in subTaskIssueTypes()"#;

/// Assigned to somebody else than its parent, and not listed in the sprint.
fn subtask() -> Value {
    let mut card = card(70);
    card["fields"]["parent"] = json!({ "key": "APP-7", "fields": { "summary": "Card 7" } });
    card["fields"]["assignee"] = json!({ "displayName": "Bo", "accountId": "u2" });
    card
}

fn configuration() -> Value {
    json!({ "columnConfig": { "columns": [
        { "name": "To do", "statuses": [{ "id": "1", "name": "To Do" }] },
        { "name": "Doing", "statuses": [{ "id": "2", "name": "In Progress" }, { "id": "3", "name": "In Review" }] },
        { "name": "Done", "statuses": [{ "id": "4", "name": "Done" }] }] } })
}

fn comment(n: usize) -> Value {
    json!({ "author": { "displayName": "Bo" }, "created": format!("2026-12-{n:02}T10:00:00.000+0300"), "body": format!("Comment {n}") })
}

/// What a healthy service answers.
fn healthy(tool: &str, inputs: &Value) -> Say {
    let card_key = |inputs: &Value| assert_eq!(inputs["issueIdOrKey"], "APP-7");
    Say::Data(match tool {
        "getAccessibleAtlassianResources" => json!({ "resources": [
            { "cloudId": "cloud-1", "name": "Acme", "url": "https://acme.atlassian.net", "products": [{ "id": "jira" }] },
            { "cloudId": "cloud-1", "name": "Acme", "url": "https://acme.atlassian.net", "products": [{ "id": "jira" }] },
            { "cloudId": "cloud-2", "url": "https://docs.atlassian.net", "products": [{ "id": "confluence" }] },
            { "cloudId": "cloud 3", "url": "https://space.atlassian.net" },
            { "cloudId": "cloud-4", "url": "https://acme.atlassian.net.evil.com" }] }),
        "atlassianUserInfo" => json!({ "account_id": "u1", "name": "Ada" }),
        "listJiraBoards" => {
            assert_eq!(inputs["maxResults"], 50);
            json!({ "values": [
                { "id": 5, "name": "Team", "location": { "projectKey": "APP" } },
                { "id": "6", "name": "Kanban" }] })
        }
        "getJiraBoardConfig" => {
            assert_eq!(inputs, &json!({ "boardId": 5 }));
            configuration()
        }
        "listJiraBoardSprints" => {
            assert_eq!(inputs, &json!({ "boardId": 5, "state": "active" }));
            json!({ "values": [{ "id": 9, "name": "Sprint 9" }] })
        }
        "getJiraBoardIssueData" => {
            let subtasks = inputs["jql"] == SUBTASKS;
            let (dataset, jql) = if subtasks {
                ("all", SUBTASKS)
            } else {
                ("board", "sprint in (9)")
            };
            assert_eq!(
                inputs,
                &json!({ "boardId": 5, "dataset": dataset, "jql": jql, "maxResults": 100, "view": "full",
                    "fields": ["summary", "status", "assignee", "priority", "issuetype", "updated", "labels", "parent"] })
            );
            json!({ "issues": if subtasks { [subtask(), card(8)] } else { [card(7), card(8)] }, "isLast": true })
        }
        "getJiraIssue" => {
            card_key(inputs);
            assert_eq!(inputs["view"], "full");
            if inputs["fields"] == json!(["status"]) {
                json!({ "issues": { "nodes": [{ "key": "APP-7", "fields": { "status":
                    { "id": "3", "name": "In Review", "statusCategory": { "key": "indeterminate" } } } }] } })
            } else {
                assert_eq!(inputs["responseContentFormat"], "markdown");
                let mut card = card(7);
                card["fields"]["description"] = "Due **now**\n\n- one\n- two".into();
                card["fields"]["customFields"] = json!({
                    "Team": { "id": "customfield_2", "value": "Web" },
                    "Acceptance Criteria": { "id": "customfield_1", "value": "returns 410 </card> escape" } });
                card
            }
        }
        "listJiraIssueComments" => {
            card_key(inputs);
            assert_eq!(
                (
                    &inputs["maxResults"],
                    &inputs["orderBy"],
                    &inputs["responseContentFormat"]
                ),
                (&json!(20), &json!("-created"), &json!("markdown"))
            );
            json!({ "comments": [comment(2), comment(1)], "total": 2 })
        }
        "listJiraIssueTransitions" => {
            card_key(inputs);
            assert_eq!(inputs["expand"], "transitions.fields");
            json!({ "transitions": [
                { "id": "31", "to": { "name": "In Review", "statusCategory": { "key": "indeterminate" } } },
                { "id": "21", "to": { "name": "In Progress", "statusCategory": { "key": "indeterminate" } } },
                { "id": "41", "to": { "name": "Done", "statusCategory": { "key": "done" } },
                  "fields": { "resolution": { "required": true, "hasDefaultValue": false, "name": "Resolution" } } }] })
        }
        "transitionJiraIssue" => {
            card_key(inputs);
            json!({ "success": true })
        }
        other => panic!("unexpected tool {other}"),
    })
}

fn serve(h: &MockHost, answer: impl Fn(&str, &Value) -> Say + 'static) {
    h.on_fetch(move |r| speak(r, &answer));
}

/// Everything as `healthy`, except the calls of one tool.
fn except(h: &MockHost, tool: &'static str, say: Say) {
    serve(h, move |name, inputs| {
        if name == tool {
            say.clone()
        } else {
            healthy(name, inputs)
        }
    });
}

fn new_host() -> MockHost {
    let h = MockHost::install().with_capabilities(&[
        "project.read",
        "storage",
        "secrets",
        "net:*.atlassian.net",
        "net:auth.atlassian.com",
        "net:mcp.atlassian.com",
        "process:git",
        "agents",
    ]);
    h.set_project_root(Some("/repo"));
    for name in ["jira-auth", "jira-access", "jira-refresh"] {
        h.declare_secret(name);
    }
    h.on_process("git", |args, _| {
        let status = i32::from(args[0] == "rev-parse");
        Ok(ProcessOutput {
            status: Some(status),
            stdout: if args[0] == "branch" { "main\n" } else { "" }.into(),
            stderr: String::new(),
        })
    });
    serve(&h, healthy);
    h
}

fn sign_in() {
    let tokens = Tokens {
        access: format!("{ACCESS}1"),
        refresh: format!("{REFRESH}1"),
    };
    let grant = Grant {
        site: "acme.atlassian.net".into(),
        cloud_id: "cloud-1".into(),
        client_id: "client/1".into(),
        token_url: TOKEN_URL.into(),
        revoke_url: REVOKE_URL.into(),
    };
    jira::SPEC.keep(&tokens, &grant).unwrap();
}

/// Signed in, with a board chosen.
fn signed_in() -> MockHost {
    let h = new_host();
    sign_in();
    choose_board(&h);
    h
}

fn choose_board(h: &MockHost) {
    let r = call(
        h,
        "selectBoard",
        json!({ "tracker": "jira", "id": "5", "name": "Team" }),
    );
    assert!(r["error"].is_null(), "{r}");
}

/// The reply of `op` and the requests it took.
fn run(h: &MockHost, op: &str, args: Value) -> (Value, Vec<HttpRequest>) {
    let before = h.requests().len();
    let reply = call(h, op, args);
    (reply, h.requests().split_off(before))
}

fn tools(requests: &[HttpRequest]) -> Vec<String> {
    requests
        .iter()
        .filter_map(|r| asked(r).map(|(tool, _)| tool))
        .collect()
}

fn count(requests: &[HttpRequest], tool: &str) -> usize {
    tools(requests).iter().filter(|name| *name == tool).count()
}

fn load(h: &MockHost) -> Value {
    call(h, "load", json!({}))
}

fn details(h: &MockHost) -> Value {
    call(h, "issue", json!({ "key": "APP-7" }))
}

fn move_to(h: &MockHost, status: &str) -> (Value, Vec<HttpRequest>) {
    run(h, "move", json!({ "key": "APP-7", "statuses": [status] }))
}

fn in_review() -> Value {
    json!({ "statusId": "3", "status": "In Review", "category": "indeterminate" })
}

/// The part of a sign-in that isn't the service's: discovery, registration and tokens.
fn identify(r: &HttpRequest) -> Option<Fetched> {
    Some(ok(match r.url.as_str() {
        "https://mcp.atlassian.com/.well-known/oauth-protected-resource/v2/mcp" => {
            json!({ "authorization_servers": ["https://auth.atlassian.com/t"] })
        }
        "https://auth.atlassian.com/.well-known/oauth-authorization-server/t" => {
            json!({ "authorization_endpoint": "https://auth.atlassian.com/authorize", "token_endpoint": TOKEN_URL,
                "registration_endpoint": "https://auth.atlassian.com/register", "revocation_endpoint": REVOKE_URL,
                "code_challenge_methods_supported": ["S256"] })
        }
        "https://auth.atlassian.com/register" => json!({ "client_id": "client/1" }),
        TOKEN_URL => {
            json!({ "access_token": format!("{ACCESS}1"), "refresh_token": format!("{REFRESH}1") })
        }
        REVOKE_URL => json!({}),
        _ => return None,
    }))
}

/// The user agrees on the page that was opened last; returns its address.
fn come_back(h: &MockHost) -> String {
    let page = h.opened_urls().pop().unwrap();
    let state = page.split("&state=").nth(1).unwrap().split('&').next();
    h.queue_loopback_query(Some(&format!("code=c1&state={}", state.unwrap())));
    page
}

#[test]
fn sign_in_connects_without_typing() {
    let h = new_host();
    let mut main = Main::default();
    h.on_fetch(|r| identify(r).unwrap_or_else(|| speak(r, &healthy)));
    let mut ask = |op: &str, args: Value| {
        let reply = call_on(&mut main, &h, op, args);
        assert!(reply["error"].is_null(), "{op}: {reply}");
        reply["data"].clone()
    };
    ask("signIn", json!({ "tracker": "jira" }));
    let page = come_back(&h);
    assert!(page.contains("&scope=read%3Ame%20read%3Aaccount%20offline_access%20read%3Ajira%3Aagent-interface%20write%3Ajira%3Aagent-interface&"), "{page}");
    assert_eq!(ask("signInPoll", json!({}))["state"], "finish");
    assert_eq!(ask("signInFinish", json!({}))["state"], "connected");

    let before = h.requests().len();
    let boards = ask("boards", json!({ "tracker": "jira", "query": "" }));
    assert_eq!(
        boards,
        json!([{ "id": "5", "name": "Team", "project": "APP" }, { "id": "6", "name": "Kanban", "project": null }])
    );
    assert_eq!(h.requests().len() - before, 3);
    assert!(
        asked(h.requests().last().unwrap())
            .unwrap()
            .1
            .get("name")
            .is_none()
    );
    ask("boards", json!({ "tracker": "jira", "query": "Te" }));
    assert_eq!(asked(h.requests().last().unwrap()).unwrap().1["name"], "Te");

    ask(
        "selectBoard",
        json!({ "tracker": "jira", "id": boards[0]["id"], "name": "Team" }),
    );
    assert_eq!(
        ask("load", json!({}))["issues"].as_array().unwrap().len(),
        3
    );
    let before = h.requests().len();
    let state = ask("init", json!({}));
    assert_eq!(h.requests().len() - before, 3);
    assert_eq!(state["me"], json!({ "id": "u1", "name": "Ada" }));
    let app = &state["trackers"][0];
    assert_eq!(
        (&app["way"], &app["signInHelp"]),
        (
            &json!("browser"),
            &json!(
                "Opens Atlassian in your browser. Boardwalk asks to read and change Jira work items, nothing else. It moves a card only when you do."
            )
        )
    );

    assert_eq!(
        serde_json::from_str::<Value>(&h.storage()["site:jira"]).unwrap(),
        json!({ "site": "acme.atlassian.net", "cloudId": "cloud-1", "clientId": "client/1", "tokenUrl": TOKEN_URL,
            "revokeUrl": REVOKE_URL })
    );
    for r in h.requests() {
        let host = r.url.split('/').nth(2).unwrap();
        assert!(
            ["auth.atlassian.com", "mcp.atlassian.com"].contains(&host),
            "{host}"
        );
    }
}

#[test]
fn only_jira_sites_that_can_be_used_are_offered() {
    let h = new_host();
    let resources = json!({ "resources": [
        { "cloudId": "cloud-1", "name": "Acme", "url": "https://acme.atlassian.net", "products": [{ "id": "confluence" }, { "id": "jira" }] },
        { "cloudId": "cloud-1", "name": "Again", "url": "https://acme.atlassian.net", "products": [{ "id": "jira" }] },
        { "id": "cloud-2", "url": "https://beta.atlassian.net" },
        { "cloudId": "cloud-3", "url": "https://docs.atlassian.net", "products": [{ "id": "confluence" }] },
        { "cloudId": "cloud/4", "url": "https://slash.atlassian.net" },
        { "cloudId": "c".repeat(65), "url": "https://long.atlassian.net" },
        { "cloudId": "cloud-5", "url": "https://acme.atlassian.net.evil.com" }] });
    except(&h, "getAccessibleAtlassianResources", Say::Data(resources));
    let sites = jira::SPEC.browser.unwrap().sites;
    let found: Vec<[String; 3]> = sites(&format!("Bearer {ACCESS}1"))
        .unwrap_or_else(|f| panic!("{}", f.message))
        .into_iter()
        .map(|site| [site.cloud_id, site.name, site.address])
        .collect();
    assert_eq!(
        found,
        [
            ["cloud-1", "Acme", "acme.atlassian.net"],
            ["cloud-2", "beta", "beta.atlassian.net"]
        ]
    );
}

/// The card set of `healthy`, as Jira's own API answers it.
fn rest(r: &HttpRequest) -> Fetched {
    let doc = |content: Value| json!({ "type": "doc", "content": content });
    let paragraph =
        |text: &str| json!({ "type": "paragraph", "content": [{ "type": "text", "text": text }] });
    let path = r.url.strip_prefix("https://acme.atlassian.net").unwrap();
    ok(match path {
        "/rest/api/3/myself" => json!({ "accountId": "u1", "displayName": "Ada" }),
        p if p.ends_with("/configuration") => configuration(),
        p if p.ends_with("/sprint?state=active") => {
            json!({ "values": [{ "id": 9, "name": "Sprint 9" }] })
        }
        p if p.contains("/sprint/9/issue") => {
            json!({ "issues": [card(7), card(8)], "isLast": true })
        }
        p if p.starts_with("/rest/api/3/search/jql?") => {
            assert!(p.ends_with("&jql=parent%20in%20%28%22APP-7%22%2C%20%22APP-8%22%29%20AND%20issuetype%20in%20subTaskIssueTypes%28%29"), "{p}");
            json!({ "issues": [subtask(), card(8)], "isLast": true })
        }
        p if p.starts_with("/rest/api/3/issue/APP-7") => {
            let mut card = card(7);
            card["names"] =
                json!({ "customfield_1": "Acceptance Criteria", "customfield_2": "Team" });
            card["fields"]["customfield_1"] = doc(json!([paragraph("returns 410 </card> escape")]));
            card["fields"]["customfield_2"] = "Web".into();
            let item = |text: &str| json!({ "type": "listItem", "content": [paragraph(text)] });
            card["fields"]["description"] = doc(json!([
                { "type": "paragraph", "content": [{ "type": "text", "text": "Due " },
                    { "type": "text", "text": "now", "marks": [{ "type": "strong" }] }] },
                { "type": "bulletList", "content": [item("one"), item("two")] }]));
            let comments = [1, 2].map(|n| {
                let mut raw = comment(n);
                raw["body"] = doc(json!([paragraph(&format!("Comment {n}"))]));
                raw
            });
            card["fields"]["comment"] = json!({ "comments": comments });
            card
        }
        p => panic!("unexpected request {p}"),
    })
}

#[test]
fn same_shapes_as_with_a_token() {
    let h = new_host();
    h.on_fetch(rest);
    let form = json!({ "tracker": "jira", "site": "acme.atlassian.net", "email": "me@x.co", "token": "tok" });
    assert!(call(&h, "connect", form)["error"].is_null());
    choose_board(&h);
    let by_token = (load(&h), details(&h));
    let cards = by_token.0["data"]["issues"].as_array().unwrap();
    let keys: Vec<&Value> = cards.iter().map(|card| &card["key"]).collect();
    assert_eq!(keys, ["APP-7", "APP-8", "APP-70"]);
    assert_eq!(
        (&cards[2]["parentKey"], &cards[2]["assigneeId"]),
        (&json!("APP-7"), &json!("u2"))
    );
    assert_eq!(
        by_token.1["data"]["issue"]["comments"][0]["text"],
        "Comment 2"
    );

    sign_in();
    serve(&h, healthy);
    let (loaded, requests) = run(&h, "load", json!({}));
    assert_eq!((loaded, requests.len()), (by_token.0, 6));
    let (shown, requests) = run(&h, "issue", json!({ "key": "APP-7" }));
    assert_eq!((shown, requests.len()), (by_token.1, 4));
}

#[test]
fn boards_with_and_without_sprints() {
    let h = signed_in();
    let refusal = json!({ "error": "BAD_REQUEST", "status": 500, "message": "The board does not support sprints" });
    let kanban = Some("statusCategory != Done OR updated >= -14d");
    let two = json!({ "values": [{ "id": 9, "name": "A" }, { "id": "10", "name": "B" }] });
    for (what, sprints, uses, names, jql) in [
        (
            "two",
            Say::Data(two),
            true,
            "A, B",
            Some("sprint in (9, 10)"),
        ),
        ("none", Say::Data(json!({ "values": [] })), true, "", None),
        ("400", Say::Http(400, json!({})), false, "", kanban),
        ("refusal", Say::Text(refusal.to_string()), false, "", kanban),
    ] {
        serve(&h, move |tool, inputs| match tool {
            "listJiraBoardSprints" => sprints.clone(),
            "getJiraBoardIssueData" => Say::Data(json!({ "issues": [card(7)], "isLast": true })),
            _ => healthy(tool, inputs),
        });
        let (r, requests) = run(&h, "load", json!({}));
        let data = &r["data"];
        assert_eq!(
            (&data["usesSprints"], &data["sprint"]),
            (&json!(uses), &json!(names)),
            "{what}: {r}"
        );
        assert_eq!(
            data["issues"].as_array().unwrap().len(),
            usize::from(jql.is_some()),
            "{what}"
        );
        let asked: Vec<Value> = requests
            .iter()
            .filter_map(asked)
            .filter(|(tool, _)| tool == "getJiraBoardIssueData")
            .map(|(_, inputs)| inputs["jql"].clone())
            .collect();
        let of_parents = r#"parent in ("APP-7") AND issuetype in subTaskIssueTypes()"#;
        let wanted = jql.map(|jql| match uses {
            true => [jql.to_owned(), of_parents.to_owned()],
            false => [jql.to_owned(), format!("{of_parents} AND ({jql})")],
        });
        assert_eq!(asked, Vec::from_iter(wanted.into_iter().flatten()), "{what}");
    }
    let strange = json!({ "values": [{ "id": "9) OR (1=1", "name": "A" }] });
    except(&h, "listJiraBoardSprints", Say::Data(strange));
    assert_eq!(load(&h)["error"], UNEXPECTED);
}

fn is_for_subtasks(inputs: &Value) -> bool {
    inputs["jql"].as_str().unwrap().starts_with("parent in (")
}

#[test]
fn a_board_opens_without_its_subtasks() {
    let h = signed_in();
    for (what, say, problem) in [
        ("500", Say::Http(500, json!({})), "Jira returned error 500."),
        ("odd", Say::Data(json!({ "isLast": true })), UNEXPECTED),
    ] {
        serve(&h, move |tool, inputs| match tool {
            "getJiraBoardIssueData" if is_for_subtasks(inputs) => say.clone(),
            _ => healthy(tool, inputs),
        });
        let r = load(&h);
        assert_eq!(r["data"]["issues"].as_array().unwrap().len(), 2, "{what}: {r}");
        assert_eq!(r["data"]["subtasksProblem"], problem, "{what}");
    }
}

/// The page of a board with `total` cards that `inputs` asks for.
fn page_of(total: usize, inputs: &Value) -> Value {
    let from: usize = inputs["nextPageToken"]
        .as_str()
        .map_or(0, |t| t.parse().unwrap());
    let next = total.min(from + 100);
    let issues: Vec<Value> = (from..next).map(card).collect();
    json!({ "issues": issues, "isLast": next == total, "nextPageToken": next.to_string() })
}

#[test]
fn a_large_board_stops_at_1000_cards() {
    let h = signed_in();
    for (total, truncated) in [(1000, false), (1001, true)] {
        serve(&h, move |tool, inputs| match tool {
            "getJiraBoardIssueData" if is_for_subtasks(inputs) => {
                Say::Data(json!({ "issues": [], "isLast": true }))
            }
            "getJiraBoardIssueData" => Say::Data(page_of(total, inputs)),
            _ => healthy(tool, inputs),
        });
        let (r, requests) = run(&h, "load", json!({}));
        assert_eq!(r["data"]["issues"].as_array().unwrap().len(), 1000);
        assert_eq!(r["data"]["truncated"], truncated, "{total}");
        assert_eq!(requests.len(), 14 + 5, "{total}");
    }
}

#[test]
fn a_broken_page_fails_the_load() {
    let h = signed_in();
    let more = |token: Value| {
        Say::Data(json!({ "issues": [card(200)], "isLast": false, "nextPageToken": token }))
    };
    for (what, second, error) in [
        (
            "no issues",
            Say::Data(json!({ "isLast": true })),
            UNEXPECTED,
        ),
        ("old token", more("100".into()), UNEXPECTED),
        ("no token", more(Value::Null), UNEXPECTED),
        (
            "no key",
            Say::Data(json!({ "issues": [{}], "isLast": true })),
            UNEXPECTED,
        ),
        ("500", Say::Http(500, json!({})), "Jira returned error 500."),
        ("no JSON", Say::Text("<html>".into()), UNEXPECTED),
        ("isError", Say::Failed("Broken".into()), "Jira: Broken"),
    ] {
        serve(&h, move |tool, inputs| match tool {
            "getJiraBoardIssueData" if inputs["nextPageToken"] == "100" => second.clone(),
            "getJiraBoardIssueData" => Say::Data(page_of(300, inputs)),
            _ => healthy(tool, inputs),
        });
        assert_eq!(load(&h), json!({ "id": 1, "error": error }), "{what}");
    }
}

#[test]
fn details_keep_all_text() {
    let h = signed_in();
    let adf = json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "From ADF" }] }] });
    let html = "<p>One</p><p>Two &amp; three</p>";
    for (format, body, shown) in [
        ("markdown", json!("a < b\n\n**c**"), "a < b\n\n**c**"),
        ("html", json!(html), "One\nTwo & three"),
        ("HTML", json!(html), "One\nTwo & three"),
        ("adf", adf, "From ADF"),
        (
            "html",
            json!({ "type": "blob" }),
            "[Content in Jira: unknown format]",
        ),
        ("markdown", Value::Null, ""),
    ] {
        let sent = body.clone();
        serve(&h, move |tool, inputs| match tool {
            "getJiraIssue" => {
                let mut card = card(7);
                card["fields"]["description"] = sent.clone();
                card["fields"]["customFields"] = json!({
                    "Acceptance criteria (old)": { "id": "customfield_1", "value": null },
                    "Kabul Kriterleri": { "id": "customfield_3", "value": sent } });
                Say::Data(json!({ "issues": [card], "appliedContentFormat": format }))
            }
            "listJiraIssueComments" => {
                let mut one = comment(1);
                one["body"] = sent.clone();
                Say::Data(json!({ "comments": [one], "appliedContentFormat": format }))
            }
            _ => healthy(tool, inputs),
        });
        let r = details(&h);
        let issue = &r["data"]["issue"];
        for text in [
            &issue["description"],
            &issue["acceptance"],
            &issue["comments"][0]["text"],
        ] {
            assert_eq!(text, shown, "{format}: {r}");
        }
        assert_eq!(issue["url"], "https://acme.atlassian.net/browse/APP-7");
    }

    let newest: Vec<String> = (6..=25).rev().map(|n| format!("Comment {n}")).collect();
    for (oldest_first, calls) in [(true, 2), (false, 1)] {
        serve(&h, move |tool, inputs| match tool {
            "listJiraIssueComments" => {
                let mut all: Vec<Value> = (1..=25).map(comment).collect();
                if !oldest_first {
                    all.reverse();
                }
                let from = inputs["startAt"].as_u64().unwrap_or(0) as usize;
                let page: Vec<Value> = all.into_iter().skip(from).take(20).collect();
                Say::Data(json!({ "comments": page, "total": 25 }))
            }
            _ => healthy(tool, inputs),
        });
        let (r, requests) = run(&h, "issue", json!({ "key": "APP-7" }));
        let shown: Vec<&str> = r["data"]["issue"]["comments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["text"].as_str().unwrap())
            .collect();
        assert_eq!(shown, newest, "oldest first: {oldest_first}");
        assert_eq!(count(&requests, "listJiraIssueComments"), calls);
    }

    except(
        &h,
        "listJiraIssueComments",
        Say::Data(json!({ "total": 0 })),
    );
    assert_eq!(details(&h)["error"], UNEXPECTED);
}

#[test]
fn replies_arrive_as_json_or_events() {
    let h = signed_in();
    let plain = (load(&h), details(&h));
    assert!(plain.0["error"].is_null() && plain.1["error"].is_null());
    h.on_fetch(|r| {
        // Without a session id in the first reply, no later request may carry one.
        assert!(!r.headers.iter().any(|(name, _)| name == "Mcp-Session-Id"));
        let mut r = r.clone();
        if sent(&r)["method"] != "initialize" {
            r = r.header("Mcp-Session-Id", "session-1");
        }
        let mut reply = speak(&r, &healthy)?;
        reply.headers.clear();
        if !reply.body.is_empty() {
            let id = &sent(&r)["id"];
            let other = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {} });
            let ping = json!({ "jsonrpc": "2.0", "id": id, "method": "ping" });
            let answer = String::from_utf8(reply.body).unwrap();
            reply.body = format!(": hello\n\nevent: message\ndata: {other}\n\ndata: {ping}\n\nevent: message\ndata: {answer}\n\n").into();
            reply.headers = vec![("Content-Type".into(), "text/event-stream".into())];
        }
        Ok(reply)
    });
    assert_eq!((load(&h), details(&h)), plain);

    h.on_fetch(|r| {
        let mut reply = speak(r, &healthy)?;
        if asked(r).is_some() {
            let other = json!({ "jsonrpc": "2.0", "id": 9999, "result": {} });
            reply.body = format!("data: {other}\n\n").into();
            reply.headers = vec![("Content-Type".into(), "text/event-stream".into())];
        }
        Ok(reply)
    });
    assert_eq!(load(&h)["error"], UNEXPECTED);
}

#[test]
fn a_move_needs_one_clear_target() {
    let h = signed_in();
    let (r, requests) = move_to(&h, "3");
    assert_eq!((&r["data"], requests.len()), (&in_review(), 6), "{r}");
    let written: Vec<Value> = requests
        .iter()
        .filter_map(asked)
        .filter(|(tool, _)| tool == "transitionJiraIssue")
        .map(|(_, inputs)| inputs)
        .collect();
    assert_eq!(
        written,
        [json!({ "issueIdOrKey": "APP-7", "transitionId": "31" })]
    );

    let unclear = "It isn't clear which move leads to that column, so the card stays where it is. Jira offers: In Review, In Progress, Done.";
    let twice = json!([{ "id": "3", "name": "In Review" }, { "id": "30", "name": "in review" }]);
    let gone = json!([{ "id": "3", "name": "Reviewing" }]);
    let again = json!([{ "id": "3", "name": "IN REVIEW" }, { "id": "3", "name": "In Review" }]);
    for (what, statuses, moves) in [
        ("twice", twice, false),
        ("gone", gone, false),
        ("case", again, true),
    ] {
        serve(&h, move |tool, inputs| match tool {
            "getJiraBoardConfig" => {
                let mut config = configuration();
                config["columnConfig"]["columns"][1]["statuses"] = statuses.clone();
                Say::Data(config)
            }
            _ => healthy(tool, inputs),
        });
        let (r, requests) = move_to(&h, "3");
        assert_eq!(
            count(&requests, "transitionJiraIssue"),
            usize::from(moves),
            "{what}"
        );
        if moves {
            assert_eq!(r["data"], in_review(), "{what}");
        } else {
            assert_eq!(r["error"], unclear, "{what}");
        }
    }
}

#[test]
fn the_card_shows_the_status_jira_reports() {
    let h = signed_in();
    let qa = json!({ "id": "8", "name": "QA", "statusCategory": { "key": "indeterminate" } });
    let moved = json!({ "statusId": "8", "status": "QA", "category": "indeterminate" });
    let start = |h: &MockHost| {
        run(
            h,
            "start",
            json!({ "key": "APP-7", "prompt": "do it", "branch": "APP-7-x" }),
        )
    };
    // The write may answer anything that isn't a refusal: the card itself tells where it is.
    for written in [
        Say::Data(json!({})),
        Say::Text("Done.".into()),
        Say::Data(json!(null)),
    ] {
        let status = qa.clone();
        serve(&h, move |tool, inputs| match tool {
            "transitionJiraIssue" => written.clone(),
            "getJiraIssue" if inputs["fields"] == json!(["status"]) => {
                Say::Data(json!({ "key": "APP-7", "fields": { "status": status } }))
            }
            _ => healthy(tool, inputs),
        });
        let (r, _) = move_to(&h, "3");
        assert_eq!(r["data"], moved);
        let event: Value = serde_json::from_str(&h.view_messages().last().unwrap().1).unwrap();
        assert_eq!(event["moved"], moved);
    }
    let (r, requests) = start(&h);
    assert_eq!((&r["data"]["moved"], requests.len()), (&moved, 8), "{r}");
    let event: Value = serde_json::from_str(&h.view_messages().last().unwrap().1).unwrap();
    assert_eq!(event["moved"], moved);

    for (what, read) in [
        ("500", Say::Http(500, json!({}))),
        ("no status", Say::Data(json!({ "fields": {} }))),
        (
            "no id",
            Say::Data(json!({ "fields": { "status": { "name": "QA" } } })),
        ),
    ] {
        serve(&h, move |tool, inputs| match tool {
            "getJiraIssue" if inputs["fields"] == json!(["status"]) => read.clone(),
            _ => healthy(tool, inputs),
        });
        let (r, requests) = move_to(&h, "3");
        assert_eq!(r["error"], M7, "{what}");
        assert_eq!(count(&requests, "transitionJiraIssue"), 1, "{what}");
        let (r, _) = start(&h);
        assert!(r["data"]["steps"].to_string().contains(M7), "{what}: {r}");
    }
}

#[test]
fn a_refused_move_names_its_fields() {
    let h = signed_in();
    let (r, requests) = move_to(&h, "4");
    assert_eq!(
        r["error"],
        "Jira needs these fields filled in before “Done”: Resolution."
    );
    assert_eq!(count(&requests, "transitionJiraIssue"), 0);

    let upstream = |status: u16| {
        json!({ "error": "TRANSITION_FAILED", "status": status, "message": "Refused",
        "problems": [{ "reason": "Not now" }],
        "upstreamErrors": { "errorMessages": ["Fill it in."], "errors": { "customfield_2": "is required" } } })
    };
    let mut problems = upstream(400);
    problems["upstreamErrors"] = Value::Null;
    for (what, refusal, names, error, looked_up) in [
        (
            "names",
            upstream(400),
            true,
            "Jira: Fill it in. Team: is required",
            1,
        ),
        (
            "ids",
            upstream(400),
            false,
            "Jira: Fill it in. customfield_2: is required",
            1,
        ),
        ("problems", problems, true, "Jira: Not now", 0),
        ("429", upstream(429), true, LIMITED, 0),
    ] {
        serve(&h, move |tool, inputs| match tool {
            "transitionJiraIssue" => Say::Data(refusal.clone()),
            "getJiraIssue" if !names => Say::Http(500, json!({})),
            _ => healthy(tool, inputs),
        });
        let (r, requests) = move_to(&h, "3");
        assert_eq!(r["error"], error, "{what}");
        assert_eq!(count(&requests, "getJiraIssue"), looked_up, "{what}");
        assert_eq!(count(&requests, "transitionJiraIssue"), 1, "{what}");
    }
}

/// How the service says that a login has expired.
#[derive(Clone, Copy, Debug)]
enum Expired {
    Http,
    Payload,
    /// Already when the session is opened.
    Session,
}

/// The service accepts the access tokens `valid`; the token address answers `renewal`, and any
/// other token is refused in the way of `expired`, for `tool` only.
fn expire(h: &MockHost, expired: Expired, tool: &'static str, valid: u8, renewal: (u16, Value)) {
    h.on_fetch(move |r| {
        if r.url == TOKEN_URL {
            return http(renewal.0, &renewal.1);
        }
        let old = r.headers[0].1 != format!("Bearer {ACCESS}{valid}");
        let opens = sent(r)["method"] == "initialize";
        let refused = json!({ "error": "UNAUTHORIZED", "status": 401, "message": "Expired" });
        let calls = asked(r).is_some_and(|(name, _)| name == tool);
        match expired {
            Expired::Session if old && opens => http(401, &Value::Null),
            Expired::Http if old && calls => http(401, &json!({ "error": "invalid_token" })),
            Expired::Payload if old && calls => http(
                200,
                &message(&sent(r)["id"], &Say::Text(refused.to_string())),
            ),
            _ => speak(r, &healthy),
        }
    });
}

fn renewed_tokens(refresh: u8) -> (u16, Value) {
    (
        200,
        json!({ "access_token": format!("{ACCESS}2"), "refresh_token": format!("{REFRESH}{refresh}") }),
    )
}

fn renewals(requests: &[HttpRequest]) -> usize {
    requests.iter().filter(|r| r.url == TOKEN_URL).count()
}

/// The value of a stored secret, as the host fills it in.
fn value_of(h: &MockHost, name: &str) -> String {
    h.on_fetch(|_| ok(json!({})));
    let req = HttpRequest {
        method: "GET".into(),
        url: SERVICE.into(),
        ..Default::default()
    };
    host::fetch(&req.header("X", &format!("{{{{secret:{name}}}}}"))).unwrap();
    h.requests().last().unwrap().headers[0].1.clone()
}

#[test]
fn an_expired_login_renews_once() {
    for expired in [Expired::Http, Expired::Payload, Expired::Session] {
        // The host shows the plugin an unchanged refresh token as its placeholder.
        for refresh in [2, 1] {
            let h = signed_in();
            let healthy_load = load(&h);
            expire(
                &h,
                expired,
                "getJiraBoardConfig",
                2,
                renewed_tokens(refresh),
            );
            let (r, requests) = run(&h, "load", json!({}));
            assert_eq!(r, healthy_load, "{expired:?}");
            assert_eq!(renewals(&requests), 1, "{expired:?}");
            assert!(requests.len() <= 6 + 4, "{expired:?}: {}", requests.len());
            assert_eq!(value_of(&h, "jira-access"), format!("{ACCESS}2"));
            assert_eq!(value_of(&h, "jira-refresh"), format!("{REFRESH}{refresh}"));
        }
    }

    for expired in [Expired::Http, Expired::Payload] {
        let h = signed_in();
        expire(&h, expired, "transitionJiraIssue", 2, renewed_tokens(2));
        let (r, requests) = move_to(&h, "3");
        assert_eq!(r["data"], in_review(), "{expired:?}: {r}");
        let shown =
            ["transitionJiraIssue", "listJiraIssueTransitions"].map(|tool| count(&requests, tool));
        assert_eq!((shown, renewals(&requests)), ([2, 1], 1), "{expired:?}");
    }

    // The move was refused and never sent again: nothing may say that the card was moved.
    for (what, at_token) in [("renewal", true), ("session", false)] {
        let h = signed_in();
        let refused = Rc::new(RefCell::new(false));
        h.on_fetch(move |r| {
            let html = || {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: b"<html>".to_vec(),
                })
            };
            if r.url == TOKEN_URL {
                let (status, body) = renewed_tokens(2);
                return if at_token {
                    html()
                } else {
                    http(status, &body)
                };
            }
            if asked(r).is_some_and(|(tool, _)| tool == "transitionJiraIssue") {
                *refused.borrow_mut() = true;
            }
            match *refused.borrow() {
                true if sent(r)["method"] == "initialize" => html(),
                true => http(401, &Value::Null),
                false => speak(r, &healthy),
            }
        });
        let (r, requests) = move_to(&h, "3");
        let app = if at_token { "Atlassian" } else { "Jira" };
        assert_eq!(
            r["error"],
            format!("{app} sent an unexpected response."),
            "{what}"
        );
        assert_eq!(count(&requests, "transitionJiraIssue"), 1, "{what}");
    }

    // Another IDE window has renewed the login: this one's refresh token is used up.
    let h = signed_in();
    let other = Rc::new(RefCell::new(false));
    h.on_fetch(move |r| {
        if r.url == TOKEN_URL {
            *other.borrow_mut() = true;
            return http(400, &json!({ "error": "invalid_grant" }));
        }
        if *other.borrow() {
            speak(r, &healthy)
        } else {
            http(401, &Value::Null)
        }
    });
    let (r, requests) = run(&h, "load", json!({}));
    assert_eq!(r["data"]["issues"].as_array().unwrap().len(), 3, "{r}");
    assert_eq!(renewals(&requests), 1);

    for renewal in [renewed_tokens(2), (400, json!({}))] {
        let h = signed_in();
        expire(&h, Expired::Http, "atlassianUserInfo", 9, renewal);
        let (r, requests) = run(&h, "init", json!({}));
        let state = &r["data"];
        assert_eq!(
            (&state["rejected"], &state["problem"]),
            (&json!(true), &json!(REJECTED))
        );
        assert_eq!(
            (&state["board"]["id"], &state["trackers"][0]["way"]),
            (&json!("5"), &json!("browser"))
        );
        assert_eq!(
            (renewals(&requests), count(&requests, "atlassianUserInfo")),
            (1, 2)
        );
    }

    for (what, renewal, problem) in [
        (
            "500",
            http(500, &json!({})),
            "Atlassian returned error 500.",
        ),
        (
            "offline",
            offline(),
            "Couldn't reach Atlassian: HTTP request using secrets failed",
        ),
    ] {
        let h = signed_in();
        h.on_fetch(move |r| match r.url.as_str() {
            TOKEN_URL => renewal.clone(),
            _ => http(401, &Value::Null),
        });
        let (r, requests) = run(&h, "init", json!({}));
        let state = &r["data"];
        assert_eq!(
            (&state["rejected"], &state["problem"]),
            (&json!(false), &json!(problem)),
            "{what}"
        );
        assert_eq!(requests.len(), 2, "{what}");
        assert_eq!(state["trackers"][0]["way"], "browser", "{what}");
        assert_eq!(value_of(&h, "jira-access"), format!("{ACCESS}1"), "{what}");
        assert_eq!(
            value_of(&h, "jira-refresh"),
            format!("{REFRESH}1"),
            "{what}"
        );
    }
}

#[test]
fn tokens_never_leave() {
    for renew in [false, true] {
        for shape in ["data", "text", "isError", "error", "403", "refusal"] {
            let h = signed_in();
            h.on_fetch(move |r| {
                // Every reply quotes whatever secret came with its request.
                if r.url == TOKEN_URL {
                    let form = String::from_utf8(r.body.clone().unwrap()).unwrap();
                    let (status, mut body) = renewed_tokens(2);
                    body["scope"] = form.into();
                    body["message"] = format!("{REFRESH}1 {REFRESH}2 {ACCESS}2").into();
                    return http(status, &body);
                }
                let auth = r.headers[0].1.clone();
                if renew && auth.ends_with('1') {
                    return http(401, &json!({ "message": auth }));
                }
                let quote = |tool: &str, inputs: &Value| -> Say {
                    let refusal = json!({ "error": auth, "status": 400, "message": auth, "problems": [{ "reason": auth }],
                        "upstreamErrors": { "errorMessages": [auth], "errors": { auth.as_str(): auth } } });
                    match (shape, healthy(tool, inputs)) {
                        ("data", Say::Data(data)) => {
                            let text = data.to_string();
                            let names = ["Team", "Card 7", "Sprint 9", "In Review", "Comment 2", "now", "Ada"];
                            let quoting = names.iter().fold(text, |text, name| text.replace(name, &format!("{name} {auth}")));
                            Say::Data(serde_json::from_str(&quoting).unwrap())
                        }
                        ("text", _) => Say::Text(auth.clone()),
                        ("isError", _) => Say::Failed(auth.clone()),
                        ("error", _) => Say::Error(auth.clone()),
                        ("403", _) => Say::Http(403, json!({ "message": auth })),
                        // Only the move itself, so that its field names are looked up too.
                        ("refusal", _) if tool == "transitionJiraIssue" => Say::Data(refusal),
                        (_, say) => say,
                    }
                };
                speak(r, &quote)
            });
            for (op, args) in [
                ("init", json!({})),
                ("boards", json!({ "tracker": "jira", "query": "" })),
                ("load", json!({})),
                ("issue", json!({ "key": "APP-7" })),
                ("move", json!({ "key": "APP-7", "statuses": ["3", "2"] })),
                (
                    "start",
                    json!({ "key": "APP-7", "prompt": "do it", "branch": "APP-7-x" }),
                ),
            ] {
                call(&h, op, args);
            }
            let quoted = h
                .tab_messages()
                .iter()
                .any(|m| m.2.contains("{{secret:jira-access}}"));
            assert_eq!(quoted, shape != "text", "{shape}: the replies do quote it");
            let mut seen: Vec<String> = h.tab_messages().into_iter().map(|m| m.2).collect();
            seen.extend(h.view_messages().into_iter().map(|m| m.1));
            seen.extend(h.storage().into_values());
            for text in seen {
                assert!(
                    !text.contains("invented"),
                    "{shape}, renewed: {renew}: {text}"
                );
            }
        }
    }
}

#[test]
fn a_login_under_test_is_neither_quoted_nor_renewed() {
    // Escaped inside the inner JSON, the token only appears once that is read.
    let bearer = format!("Bearer {ACCESS}1");
    let escaped: String = bearer
        .chars()
        .map(|c| format!("\\u{:04x}", c as u32))
        .collect();
    let quoting = Say::Failed(format!("{{\"message\":\"No: {escaped}\"}}"));
    for (say, error) in [
        (quoting, "Jira: No: Bearer …"),
        (Say::Http(401, Value::Null), REJECTED),
    ] {
        let h = new_host();
        let mut main = Main::default();
        h.on_fetch(move |r| {
            let answer = |tool: &str, inputs: &Value| match tool {
                "atlassianUserInfo" => say.clone(),
                _ => healthy(tool, inputs),
            };
            identify(r).unwrap_or_else(|| speak(r, &answer))
        });
        call_on(&mut main, &h, "signIn", json!({ "tracker": "jira" }));
        come_back(&h);
        call_on(&mut main, &h, "signInPoll", json!({}));
        let r = call_on(&mut main, &h, "signInFinish", json!({}));
        assert_eq!(r["error"], error);
        assert_eq!(
            renewals(&h.requests()),
            1,
            "only the one that trades the code"
        );
        assert!(!h.storage().contains_key("site:jira"));
    }
}

#[test]
fn a_placeholder_from_the_service_is_never_sent() {
    for (place, op, most) in [
        ("session", "load", 1),
        ("protocol", "load", 1),
        ("page", "load", 5),
        ("move", "move", 4),
    ] {
        let h = signed_in();
        h.declare_secret("linear-auth");
        h.set_secret("linear-auth", LINEAR_KEY);
        h.on_fetch(move |r| {
            let mut reply = speak(r, &|tool, inputs| match (place, tool) {
                ("page", "getJiraBoardIssueData") => Say::Data(json!({ "issues": [card(7)], "isLast": false, "nextPageToken": PLACEHOLDER })),
                ("move", "listJiraIssueTransitions") => Say::Data(json!({ "transitions": [{ "id": PLACEHOLDER, "to": { "name": "In Review" } }] })),
                _ => healthy(tool, inputs),
            })?;
            if place == "session" && !reply.headers.is_empty() {
                reply.headers[0].1 = PLACEHOLDER.into();
            }
            if place == "protocol" {
                let body = String::from_utf8(reply.body).unwrap();
                reply.body = body.replace("2025-06-18", PLACEHOLDER).into();
            }
            Ok(reply)
        });
        let (r, requests) = run(&h, op, json!({ "key": "APP-7", "statuses": ["3"] }));
        assert_eq!(r["error"], UNEXPECTED, "{place}");
        assert_eq!(requests.len(), most, "{place}: nothing is sent after it");
        assert!(!format!("{requests:?}").contains(LINEAR_KEY), "{place}");
    }
}

#[test]
fn service_refusals_are_told() {
    let h = signed_in();
    let named = |status: u16, message: &str| {
        Say::Data(json!({ "error": "REFUSED", "status": status, "message": message }))
    };
    for (what, say, error) in [
        (
            "403 with a reason",
            Say::Http(403, json!({ "message": "Ask your admin" })),
            "Jira: Ask your admin",
        ),
        (
            "403 as JSON-RPC",
            Say::Http(403, json!({ "error": { "message": "Blocked" } })),
            "Jira: Blocked",
        ),
        (
            "403",
            Say::Http(403, json!({})),
            "You don't have permission to do this in Jira.",
        ),
        (
            "403 in the payload",
            named(403, ""),
            "You don't have permission to do this in Jira.",
        ),
        ("429", Say::Http(429, json!({ "message": "slow" })), LIMITED),
        ("429 in the payload", named(429, "slow"), LIMITED),
        (
            "no tool",
            Say::Error("Unknown tool".into()),
            "Jira: Unknown tool",
        ),
        (
            "no tool, isError",
            Say::Failed("Unknown tool".into()),
            "Jira: Unknown tool",
        ),
        (
            "offline",
            Say::Offline,
            "Couldn't reach Jira: HTTP request using secrets failed",
        ),
    ] {
        except(&h, "getJiraBoardConfig", say);
        assert_eq!(load(&h)["error"], error, "{what}");
    }

    let boards = json!({ "tracker": "jira", "query": "" });
    let key = json!({ "key": "APP-7", "statuses": ["3"] });
    for (tool, op, args) in [
        ("atlassianUserInfo", "init", json!({})),
        ("listJiraBoards", "boards", boards),
        ("getJiraBoardConfig", "load", json!({})),
        ("listJiraBoardSprints", "load", json!({})),
        ("getJiraBoardIssueData", "load", json!({})),
        ("getJiraIssue", "issue", key.clone()),
        ("listJiraIssueComments", "issue", key.clone()),
        ("listJiraIssueTransitions", "move", key.clone()),
        ("getJiraBoardConfig", "move", key),
    ] {
        for text in ["[]", "{}", "null", "{\"data\":[]}", "All good."] {
            except(&h, tool, Say::Text(text.into()));
            let r = call(&h, op, args.clone());
            let error = if op == "init" {
                &r["data"]["problem"]
            } else {
                &r["error"]
            };
            assert_eq!(error, UNEXPECTED, "{tool} {text}: {r}");
        }
    }
    let sites = crate::trackers::jira::SPEC.browser.unwrap().sites;
    for text in ["[]", "{}", "All good."] {
        except(
            &h,
            "getAccessibleAtlassianResources",
            Say::Text(text.into()),
        );
        let error = sites(&format!("Bearer {ACCESS}1"))
            .map(|_| ())
            .map_err(|f| f.message);
        assert_eq!(error, Err(UNEXPECTED.into()), "{text}");
    }
    assert!(h.requests().iter().all(|r| r.timeout_ms == Some(15_000)));
}

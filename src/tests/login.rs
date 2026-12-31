use super::*;

const TOKEN: &str = "not-a-real-token-1";
const ENCODED: &str = "bmV3QHguY286bm90LWEtcmVhbC10b2tlbi0x";
const LINEAR_KEY: &str = "lin_api_not_a_real_key";

fn reply(status: u16, body: Value) -> Result<HttpResponse, openidea_plugin::Error> {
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

fn offline() -> Result<HttpResponse, openidea_plugin::Error> {
    Err(openidea_plugin::Error::Failed("offline".into()))
}

fn new_host() -> MockHost {
    let h = MockHost::install().with_capabilities(&[
        "project.read",
        "storage",
        "secrets",
        "net:*.atlassian.net",
        "net:api.linear.app",
    ]);
    h.declare_secret("jira-auth");
    h.declare_secret("linear-auth");
    h
}

fn connect_jira(h: &MockHost) -> Value {
    call(
        h,
        "connect",
        json!({ "tracker": "jira", "site": "other.atlassian.net", "email": "new@x.co", "token": TOKEN }),
    )
}

fn connect_linear(h: &MockHost) -> Value {
    call(
        h,
        "connect",
        json!({ "tracker": "linear", "token": LINEAR_KEY }),
    )
}

fn connected(h: &MockHost, tracker: usize) -> Value {
    call(h, "init", json!({}))["data"]["trackers"][tracker]["connected"].clone()
}

#[test]
fn bad_login_fields_send_no_request() {
    let jira = |site: &str, email: &str, token: &str| json!({ "tracker": "jira", "site": site, "email": email, "token": token });
    let linear = |token: &str| json!({ "tracker": "linear", "token": token });
    let (address, both, key) = (
        "The Jira address must look like your-company.atlassian.net.",
        "An email and an API token are required.",
        "That doesn't look like a Linear API key.",
    );
    let h = new_host();
    h.on_fetch(|_| ok(json!({})));
    for (args, message) in [
        (jira("", "a@b.c", "x"), address),
        (jira("evil.com", "a@b.c", "x"), address),
        (jira("acme.atlassian.net", " ", "x"), both),
        (jira("acme.atlassian.net", "a:b@c.d", "x"), both),
        (jira("acme.atlassian.net", "a@b.c", " "), both),
        (linear(" "), "An API key is required."),
        (linear("{{secret:jira-auth}}"), key),
        (linear("lin_{x}"), key),
        (linear("lin api"), key),
        (linear("lin_ş"), key),
    ] {
        assert_eq!(
            call(&h, "connect", args.clone())["error"],
            message,
            "{args}"
        );
    }
    assert!(h.requests().is_empty() && h.storage().is_empty());
    assert_eq!(
        (connected(&h, 0), connected(&h, 1)),
        (false.into(), false.into())
    );
}

fn old_login_survives(answer: fn() -> Result<HttpResponse, openidea_plugin::Error>, message: &str) {
    let (h, _) = setup("new", "");
    let before = h.storage();
    h.on_fetch(move |_| answer());
    assert_eq!(connect_jira(&h)["error"], message);
    let tried = h.requests().pop().unwrap();
    assert_eq!(
        (tried.url.as_str(), tried.headers[0].1.as_str()),
        (
            "https://other.atlassian.net/rest/api/3/myself",
            format!("Basic {ENCODED}").as_str()
        )
    );
    assert_eq!(h.storage(), before);

    // `respond` accepts only the old header and the old site.
    h.on_fetch(|r| respond(r, "new"));
    let state = call(&h, "init", json!({}));
    assert_eq!(
        (
            &state["data"]["trackers"][0]["connected"],
            &state["data"]["me"]["name"]
        ),
        (&json!(true), &json!("Ada")),
        "{state}"
    );
}

#[test]
fn a_rejected_login_leaves_the_old_one() {
    old_login_survives(
        || reply(401, Value::Null),
        "Jira rejected the sign-in. Check your credentials.",
    );
}

#[test]
fn an_unreachable_app_leaves_the_old_login() {
    old_login_survives(offline, "Couldn't reach Jira: offline");
}

#[test]
fn a_first_login_that_fails_stores_nothing() {
    let h = new_host();
    for (answer, why) in [
        (
            (|| reply(401, Value::Null)) as fn() -> _,
            "rejected the sign-in",
        ),
        (offline, "offline"),
    ] {
        h.on_fetch(move |_| answer());
        for (tracker, r) in [(0, connect_jira(&h)), (1, connect_linear(&h))] {
            assert!(r["error"].as_str().unwrap().contains(why), "{r}");
            assert_eq!(connected(&h, tracker), false);
        }
    }
    assert!(!h.storage().keys().any(|k| k.starts_with("site:")));
}

#[test]
fn a_login_whose_site_cant_be_saved_is_removed() {
    let (h, _) = setup("new", "");
    let h = h.with_capabilities(&["project.read", "secrets", "net:*.atlassian.net"]);
    h.on_fetch(|_| ok(json!({})));
    assert_eq!(
        connect_jira(&h)["error"],
        "permission denied: storage is not granted"
    );
    let h = h.with_capabilities(&["project.read", "storage", "secrets", "net:*.atlassian.net"]);
    assert_eq!(
        connected(&h, 0),
        false,
        "the new token must not be used with the old site"
    );
}

#[test]
fn a_good_login_is_stored_after_the_test() {
    let h = new_host();
    h.on_fetch(|_| ok(json!({ "accountId": "u1", "displayName": "Ada" })));
    assert!(connect_jira(&h)["error"].is_null());
    let sent: Vec<_> = h
        .requests()
        .into_iter()
        .map(|r| r.headers[0].1.clone())
        .collect();
    assert_eq!(sent, [format!("Basic {ENCODED}")]);
    assert_eq!(h.storage()["site:jira"], "other.atlassian.net");

    h.set_secret("jira-auth", "Basic other");
    call(&h, "boards", json!({ "tracker": "jira" }));
    assert_eq!(
        h.requests().last().unwrap().headers[0].1,
        "Basic other",
        "later requests use the host's stored secret"
    );
}

/// No 8-character piece of the secret is in the text.
fn assert_hidden(text: &str, secret: &str) {
    for i in 0..=secret.len() - 8 {
        assert!(!text.contains(&secret[i..i + 8]), "{text}");
    }
}

#[test]
fn an_echoed_jira_login_never_reaches_the_reply() {
    let header = format!("Basic {ENCODED}");
    let said = |text: String| reply(400, json!({ "errorMessages": [text] }));
    let h = new_host();
    for answer in [
        said(format!("Bad header {header}.")),
        said(format!("Bad value {ENCODED}.")),
        // The cut at 300 characters must not leave the start of the login behind.
        said(format!("{}{header}", "x".repeat(275))),
        reply(
            400,
            json!({ "errors": { header.as_str(): "Unknown field." } }),
        ),
        Err(openidea_plugin::Error::Failed(format!(
            "can't send {header}"
        ))),
    ] {
        h.on_fetch(move |_| answer.clone());
        let r = connect_jira(&h).to_string();
        assert!(
            r.contains("Jira") && r.contains('…') && !r.contains("Basic"),
            "{r}"
        );
        assert_hidden(&r, ENCODED);
    }
}

#[test]
fn an_echoed_linear_key_never_reaches_the_reply() {
    let quoted = format!("Bad key {LINEAR_KEY}.");
    let h = new_host();
    for (status, body) in [
        (400, json!({ "errors": [{ "message": quoted }] })),
        (200, json!({ "errors": [{ "message": quoted }] })),
        (
            200,
            json!({ "errors": [{ "message": "No.", "extensions": { "userPresentableMessage": quoted } }] }),
        ),
    ] {
        h.on_fetch(move |_| reply(status, body.clone()));
        let r = connect_linear(&h);
        assert_eq!(r["error"], "Linear: Bad key ….");
    }
}

#[test]
fn tokens_stay_out_of_storage_and_replies() {
    let (h, _) = setup("new", "");
    assert!(call(&h, "load", json!({}))["error"].is_null());
    assert!(call(&h, "move", json!({ "key": "APP-7", "statuses": ["3"] }))["error"].is_null());
    let seen = format!(
        "{:?}{:?}{:?}",
        h.storage(),
        h.tab_messages(),
        h.view_messages()
    )
    .replace('\\', "");
    assert!(
        !seen.contains("Basic") && !seen.contains("\"tok\"") && !seen.contains("me@x.co"),
        "{seen}"
    );
    assert_hidden(&seen, "bWVAeC5jbzp0b2s=");
}

#[test]
fn every_request_has_a_time_limit() {
    let (jira, _) = setup("new", "");
    let run = |h: &MockHost, key: &str, status: &str| {
        for (op, args) in [
            ("load", json!({})),
            ("issue", json!({ "key": key })),
            ("move", json!({ "key": key, "statuses": [status] })),
        ] {
            let r = call(h, op, args);
            assert!(r["error"].is_null(), "{r}");
        }
        assert!(h.requests().iter().all(|r| r.timeout_ms == Some(15_000)));
    };
    run(&jira, "APP-7", "3");

    let linear = new_linear();
    run(&linear, "ENG-4", "s2");
}

/// Connected, with a board; one answer that fits every query.
fn new_linear() -> MockHost {
    let h = new_host();
    let states = json!({ "nodes": [{ "id": "s2", "name": "In Progress", "type": "started", "position": 1.0 }] });
    h.on_fetch(move |_| {
        ok(json!({ "data": {
            "viewer": { "id": "u", "displayName": "Ada" }, "team": { "states": states }, "issues": { "nodes": [], "pageInfo": { "hasNextPage": false } },
            "issue": { "identifier": "ENG-4", "team": { "states": states } }, "issueUpdate": { "success": true } } }))
    });
    assert!(connect_linear(&h)["error"].is_null());
    call(
        &h,
        "selectBoard",
        json!({ "tracker": "linear", "id": "t1", "name": "Engineering" }),
    );
    h
}

const LOOKUP: &str = "https://acme.atlassian.net/rest/api/3/issue/APP-7?fields=customfield_10010,fixVersions&expand=names";

fn lookups(h: &MockHost) -> Vec<String> {
    h.requests()
        .into_iter()
        .map(|r| r.url)
        .filter(|url| url.contains("?fields="))
        .collect()
}

/// Jira refuses every move with `refusal` and answers the search for field names with `names`.
fn refusing(refusal: (u16, Value), names: (u16, Value)) -> MockHost {
    let (h, _) = setup("new", "");
    h.on_fetch(
        move |r| match (r.method.as_str(), r.url.contains("?fields=")) {
            ("POST", _) => reply(refusal.0, refusal.1.clone()),
            (_, true) => reply(names.0, names.1.clone()),
            _ => respond(r, "new"),
        },
    );
    h
}

#[test]
fn refused_fields_are_named() {
    let refusal = json!({ "errorMessages": ["Fill in the fields."], "errors": { "customfield_10010": "Pick a team.", "fixVersions": "Required." } });
    let h = refusing(
        (400, refusal),
        (200, json!({ "names": { "customfield_10010": "Team" } })),
    );
    let text = "Jira: Fill in the fields. Team: Pick a team. fixVersions: Required.";

    let r = call(&h, "move", json!({ "key": "APP-7", "statuses": ["3"] }));
    assert_eq!((&r["error"], &r["data"]), (&json!(text), &Value::Null));
    assert_eq!(lookups(&h), [LOOKUP]);

    let r = call(
        &h,
        "start",
        json!({ "key": "APP-7", "prompt": "do it", "branch": "APP-7-x" }),
    );
    assert_eq!(
        r["data"]["steps"][1],
        json!({ "name": "status", "state": "fail", "text": text })
    );
    assert_eq!(r["data"]["moved"], Value::Null);
}

#[test]
fn refused_fields_without_names_keep_their_key() {
    let field = json!({ "errors": { "customfield_10010": "Pick a team." } });
    for (refusal, text, searches) in [
        (
            (400, field.clone()),
            "Jira: customfield_10010: Pick a team.",
            1,
        ),
        (
            (
                400,
                json!({ "errorMessages": ["Not allowed."], "errors": {} }),
            ),
            "Jira: Not allowed.",
            0,
        ),
        (
            (429, field),
            "Jira's rate limit was reached. Wait a moment and try again.",
            0,
        ),
    ] {
        let h = refusing(refusal, (500, Value::Null));
        assert_eq!(
            call(&h, "move", json!({ "key": "APP-7", "statuses": ["3"] }))["error"],
            text
        );
        assert_eq!(lookups(&h).len(), searches, "{text}");
    }
}

#[test]
fn linear_refusals_keep_the_card() {
    let states = json!({ "issue": { "team": { "states": { "nodes": [{ "id": "s2", "name": "In Progress", "type": "started", "position": 1.0 }] } } } });
    for (refusal, text) in [
        (
            json!({ "data": { "issueUpdate": { "success": false } } }),
            "Linear didn't move the card.",
        ),
        (
            json!({ "data": null, "errors": [{ "message": "Archived issue" }] }),
            "Linear: Archived issue",
        ),
    ] {
        let h = new_linear();
        let states = states.clone();
        h.on_fetch(move |r| {
            let sent: Value = serde_json::from_slice(r.body.as_ref().unwrap()).unwrap();
            ok(if sent["query"] == linear::MOVE {
                refusal.clone()
            } else {
                json!({ "data": states })
            })
        });
        let r = call(&h, "move", json!({ "key": "ENG-4", "statuses": ["s2"] }));
        assert_eq!((&r["error"], &r["data"]), (&json!(text), &Value::Null));
    }
}

#[test]
fn a_403_shows_a_reason() {
    let (h, _) = setup("new", "");
    for (body, text) in [
        (
            json!({ "errorMessages": ["The board is private."] }),
            "Jira: The board is private.",
        ),
        (Value::Null, "You don't have permission to do this in Jira."),
    ] {
        h.on_fetch(move |_| reply(403, body.clone()));
        assert_eq!(call(&h, "load", json!({}))["error"], text);
    }
}

#[test]
fn a_placeholder_in_a_reply_is_never_sent() {
    const PLACEHOLDER: &str = "{{secret:linear-auth}}";
    let refused = |h: &MockHost, app: &str, op: &str, args: Value, sent: usize| {
        let before = h.requests().len();
        let r = call(h, op, args);
        assert_eq!(
            r["error"],
            format!("{app} sent an unexpected response."),
            "{op}: {r}"
        );
        assert_eq!(h.requests().len() - before, sent, "{app} {op}");
    };

    let (jira, _) = setup("new", "");
    jira.set_secret("linear-auth", LINEAR_KEY);
    jira.on_fetch(|r| match r.url.as_str() {
        url if url.contains("/sprint/9/issue") => ok(json!({
            "issues": [], "nextPageToken": PLACEHOLDER, "isLast": url.contains("nextPageToken")
        })),
        url if url.contains("/transitions") && r.method == "GET" => ok(json!({
            "transitions": [{ "id": PLACEHOLDER, "to": { "id": "3", "name": "In Review" } }]
        })),
        url if url.contains("/board?") => ok(json!({ "values": [] })),
        _ => respond(r, "new"),
    });
    refused(&jira, "Jira", "load", json!({}), 3);
    let to_review = json!({ "key": "APP-7", "statuses": ["3"] });
    refused(&jira, "Jira", "move", to_review, 1);
    let search = |tracker: &str| json!({ "tracker": tracker, "query": PLACEHOLDER });
    refused(&jira, "Jira", "boards", search("jira"), 0);

    let linear = new_linear();
    linear.on_fetch(|_| {
        ok(json!({ "data": {
            "team": { "states": { "nodes": [] } }, "teams": { "nodes": [] },
            "issues": { "nodes": [], "pageInfo": { "hasNextPage": true, "endCursor": PLACEHOLDER } } } }))
    });
    refused(&linear, "Linear", "load", json!({}), 2);
    refused(&linear, "Linear", "boards", search("linear"), 0);
}

#[test]
fn an_unclear_target_moves_nothing() {
    let (h, _) = setup("new", "");
    h.on_fetch(|r| {
        if r.method == "GET" && r.url.contains("/transitions") {
            ok(json!({ "transitions": [
                { "id": "31", "to": { "id": "", "name": "In Review" } },
                { "id": "21", "to": { "id": "", "name": "In Progress", "statusCategory": { "key": "indeterminate" } } },
            ] }))
        } else {
            respond(r, "new")
        }
    });
    let posts = || h.requests().iter().filter(|r| r.method == "POST").count();
    for statuses in [json!(["3"]), json!(["", "3"])] {
        let r = call(&h, "move", json!({ "key": "APP-7", "statuses": statuses }));
        assert_eq!(
            r["error"],
            "It isn't clear which move leads to that column, so the card stays where it is. Jira offers: In Review, In Progress."
        );
    }
    assert_eq!(posts(), 0);

    let r = call(
        &h,
        "start",
        json!({ "key": "APP-7", "prompt": "do it", "branch": "APP-7-x" }),
    );
    assert_eq!(
        r["data"]["moved"],
        json!({ "statusId": "", "status": "In Progress", "category": "indeterminate" })
    );
    assert_eq!(posts(), 1);
}

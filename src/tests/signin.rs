use super::*;
use crate::trackers::signin::{Renewal, Service, Tokens, renew, revoke};
use crate::trackers::{Browser, Failure, Grant, Moved, Spec, Tracker, request, send};
use openidea_plugin::host;

const ACCESS: &str = "invented-access-token/1+a=";
const REFRESH: &str = "invented-refresh-token/1+r=";
const URL: &str = "https://mcp.atlassian.com/v2/mcp";

type Fetched = Result<HttpResponse, openidea_plugin::Error>;

fn new_host() -> MockHost {
    MockHost::install().with_capabilities(&[
        "project.read",
        "storage",
        "secrets",
        "net:*.atlassian.net",
        "net:*.atlassian.com",
    ])
}

fn get(url: &str) -> HttpRequest {
    HttpRequest {
        method: "GET".into(),
        url: url.into(),
        ..Default::default()
    }
}

/// Everything `send` hands back, as one text.
fn all_of(sent: Result<crate::trackers::Reply, Failure>) -> String {
    match sent {
        Ok(reply) => format!("{} {:?}", reply.body, reply.headers),
        Err(f) => format!("{} {}", f.message, f.body),
    }
}

#[test]
fn every_raw_value_is_hidden() {
    let h = new_host();
    let bearer = format!("Bearer {ACCESS}");
    // The start of the refresh token: hiding it first would leave the rest of the longer one behind.
    let part = &REFRESH[..20];
    let raw = [part, bearer.as_str(), REFRESH];
    let said = format!("<{bearer}> <{ACCESS}> <{REFRESH}> <{part}>");
    let escaped: String = said
        .chars()
        .map(|c| format!("\\u{:04x}", c as u32))
        .collect();
    let answer = |status: u16, body: String| -> Fetched {
        Ok(HttpResponse {
            status,
            headers: vec![("X-Echo".into(), said.clone())],
            body: body.into_bytes(),
        })
    };
    for (what, answer) in [
        (
            "error text",
            answer(400, json!({ "message": said }).to_string()),
        ),
        (
            "body",
            answer(200, json!({ "a": [{ "b": said }] }).to_string()),
        ),
        ("key", answer(200, json!({ said.as_str(): 1 }).to_string())),
        ("escaped", answer(200, format!("{{\"a\":\"{escaped}\"}}"))),
        (
            "fetch error",
            Err(openidea_plugin::Error::Failed(said.clone())),
        ),
    ] {
        h.on_fetch(move |_| answer.clone());
        let text = all_of(send("App", get(URL), &raw, |b| {
            b["message"].as_str().map(str::to_owned)
        }));
        assert!(text.contains("<…> <…> <…> <…>"), "{what}: {text}");
        assert!(!text.contains("invented"), "{what}: {text}");
    }

    let masked = "Bearer {{secret:jira-access}}";
    h.on_fetch(move |_| ok(json!({ "a": masked })));
    let text = all_of(send("App", get(URL), &[masked], |_| None));
    assert!(text.contains(masked), "{text}");
}

#[test]
fn event_streams_are_read() {
    let h = new_host();
    let stream = |kind: &str, body: &str| {
        let answer = HttpResponse {
            status: 200,
            headers: vec![("Content-type".into(), kind.into())],
            body: body.as_bytes().to_vec(),
        };
        h.on_fetch(move |_| Ok(answer.clone()));
        send("App", get(URL), &[], |_| None)
            .map(|r| r.body)
            .map_err(|f| f.message)
    };
    let body =
        "event: message\r\ndata: {\"id\":1}\r\n\r\ndata: ping\r\n\r\ndata: {\"id\":\r\ndata: 2}";
    for kind in ["text/event-stream", "Text/Event-Stream; charset=utf-8"] {
        assert_eq!(
            stream(kind, body),
            Ok(json!([{ "id": 1 }, { "id": 2 }])),
            "{kind}"
        );
    }
    assert_eq!(
        stream("application/json", body),
        Err("App sent an unexpected response.".into())
    );
    assert!(h.requests().iter().all(|r| r.timeout_ms == Some(15_000)));
}

const TOKEN_URL: &str = "https://auth.atlassian.com/oauth/token";
const REVOKE_URL: &str = "https://auth.atlassian.com/oauth/revoke";
const BASIC: &str = "Basic bWVAeC5jbzp0b2s=";
const SECRETS: [&str; 3] = ["jira-auth", "jira-access", "jira-refresh"];
const W1: &str = "Disconnected, but Atlassian didn't confirm that the sign-in was revoked. You can remove Boardwalk in your Atlassian account under connected apps.";

/// Shows which `Authorization` value it was opened with.
struct Signed {
    auth: String,
}

impl Tracker for Signed {
    fn name(&self) -> &'static str {
        "Jira"
    }
    fn me(&self) -> Result<Value, Failure> {
        request(&jira::SPEC, &self.auth, "GET", URL.into(), None, |_| None)
    }
    fn boards(&self, _: &str) -> Result<Value, Failure> {
        unreachable!()
    }
    fn board(&self, _: &str) -> Result<Value, Failure> {
        unreachable!()
    }
    fn issue(&self, _: &str) -> Result<Value, Failure> {
        unreachable!()
    }
    fn moves(&self, _: &str) -> Result<Vec<Move>, Failure> {
        unreachable!()
    }
    fn apply(&self, _: &str, _: &Move) -> Result<Moved, Failure> {
        unreachable!()
    }
}

const BROWSER: Browser = Browser {
    service: Service {
        app: "Atlassian",
        metadata: "https://mcp.atlassian.com/.well-known/oauth-protected-resource/v2/mcp",
        resource: URL,
        hosts: &["auth.atlassian.com", "mcp.atlassian.com"],
        scopes: "offline_access",
    },
    access: "jira-access",
    refresh: "jira-refresh",
    help: "Opens the browser.",
    sites: |_| Ok(vec![]),
    open: |auth, _, _| Box::new(Signed { auth }),
};

const SPEC: Spec = Spec {
    browser: Some(BROWSER),
    ..jira::SPEC
};

fn grant() -> Grant {
    Grant {
        site: "acme.atlassian.net".into(),
        cloud_id: "cloud-1".into(),
        client_id: "client/1".into(),
        token_url: TOKEN_URL.into(),
        revoke_url: REVOKE_URL.into(),
    }
}

fn tokens(n: u8) -> Tokens {
    Tokens {
        access: format!("{ACCESS}{n}"),
        refresh: format!("{REFRESH}{n}"),
    }
}

/// A host that knows `secrets` and answers every request with `{}`.
fn host_with(secrets: &[&str]) -> MockHost {
    let h = new_host();
    secrets.iter().for_each(|name| h.declare_secret(name));
    h.on_fetch(|_| ok(json!({})));
    h
}

fn without_storage(h: MockHost) -> MockHost {
    h.with_capabilities(&[
        "project.read",
        "secrets",
        "net:*.atlassian.net",
        "net:*.atlassian.com",
    ])
}

fn with_storage(h: MockHost) -> MockHost {
    h.with_capabilities(&[
        "project.read",
        "storage",
        "secrets",
        "net:*.atlassian.net",
        "net:*.atlassian.com",
    ])
}

fn connect_token() -> Result<Option<String>, String> {
    let form = |field: &str| match field {
        "site" => "acme.atlassian.net".to_owned(),
        "email" => "me@x.co".to_owned(),
        _ => "tok".to_owned(),
    };
    SPEC.connect(&form).map_err(|e| e.to_string())
}

fn keep(n: u8) -> Result<Option<String>, String> {
    SPEC.keep(&tokens(n), &grant()).map_err(|e| e.to_string())
}

fn set() -> Vec<&'static str> {
    SECRETS
        .into_iter()
        .filter(|name| host::secret_is_set(name))
        .collect()
}

/// The way that is connected, and the `Authorization` value the next request goes out with.
fn login_of(h: &MockHost) -> (Value, String) {
    let client = SPEC.client("5").map_err(|e| e.to_string()).unwrap();
    client.me().map_err(|f| f.message).unwrap();
    (
        SPEC.describe()["way"].clone(),
        h.requests().last().unwrap().headers[0].1.clone(),
    )
}

/// The value of a stored secret, as the host fills it in.
fn value_of(h: &MockHost, name: &str) -> String {
    host::fetch(&get(URL).header("X", &format!("{{{{secret:{name}}}}}"))).unwrap();
    h.requests().last().unwrap().headers[0].1.clone()
}

fn posts(h: &MockHost) -> Vec<(String, String)> {
    let text = |r: HttpRequest| (r.url, String::from_utf8(r.body.unwrap()).unwrap());
    h.requests()
        .into_iter()
        .filter(|r| r.method == "POST")
        .map(text)
        .collect()
}

fn revocations(n: u8) -> Vec<(String, String)> {
    ["refresh", "access"]
        .map(|kind| {
            let letter = &kind[..1];
            let body = format!("token=invented-{kind}-token%2F1%2B{letter}%3D{n}&token_type_hint={kind}_token&client_id=client%2F1");
            (REVOKE_URL.into(), body)
        })
        .into()
}

#[test]
fn ways_replace_each_other() {
    let h = host_with(&SECRETS);
    let shown = SPEC.describe();
    assert_eq!(
        (&shown["way"], &shown["signIn"], &shown["signInHelp"]),
        (&Value::Null, &json!(true), &json!("Opens the browser."))
    );
    let linear = linear::SPEC.describe();
    assert_eq!(
        (&linear["signIn"], &linear["signInHelp"]),
        (&json!(false), &json!(""))
    );

    let form = json!({ "tracker": "jira", "site": "acme.atlassian.net", "email": "me@x.co", "token": "tok" });
    assert_eq!(
        call(&h, "connect", form)["data"],
        json!({ "warning": null })
    );
    assert_eq!(login_of(&h), ("token".into(), BASIC.into()));

    let raw = json!({ "site": "acme.atlassian.net", "cloudId": "cloud-1", "clientId": "client/1", "tokenUrl": TOKEN_URL, "revokeUrl": REVOKE_URL });
    for n in [1, 2] {
        assert_eq!(keep(n), Ok(None));
        assert_eq!(
            login_of(&h),
            ("browser".into(), format!("Bearer {ACCESS}{n}"))
        );
        assert_eq!(set(), ["jira-access", "jira-refresh"]);
        assert_eq!(
            serde_json::from_str::<Value>(&h.storage()["site:jira"]).unwrap(),
            raw
        );
    }
    assert!(posts(&h).is_empty(), "a replaced sign-in isn't revoked");

    assert_eq!(connect_token(), Ok(None));
    assert_eq!(posts(&h), revocations(2));
    assert_eq!(login_of(&h), ("token".into(), BASIC.into()));
    assert_eq!(
        (set(), h.storage()["site:jira"].as_str()),
        (vec!["jira-auth"], "acme.atlassian.net")
    );

    let r = call(&h, "disconnect", json!({ "tracker": "jira" }));
    assert_eq!(r["data"], json!({ "warning": null }));
    assert_eq!(SPEC.describe()["way"], Value::Null);

    keep(3).unwrap();
    h.on_fetch(|r| {
        Ok(HttpResponse {
            status: if r.url == REVOKE_URL { 500 } else { 200 },
            ..Default::default()
        })
    });
    assert_eq!(connect_token(), Ok(Some(W1.into())));
    assert_eq!(set(), ["jira-auth"]);
}

#[test]
fn a_failed_switch_keeps_the_working_login() {
    for (declared, storage) in [
        (&["jira-auth", "jira-access"][..], true),
        (&["jira-auth", "jira-refresh"], true),
        (&SECRETS, false),
    ] {
        let mut h = host_with(declared);
        connect_token().unwrap();
        if !storage {
            h = without_storage(h);
        }
        assert!(keep(1).is_err(), "{declared:?}");
        let h = with_storage(h);
        assert_eq!(set(), ["jira-auth"], "{declared:?}");
        assert_eq!(login_of(&h), ("token".into(), BASIC.into()));
    }

    let browser = ("browser".into(), format!("Bearer {ACCESS}1"));
    let h = host_with(&SECRETS);
    keep(1).unwrap();
    let refused = || {
        Ok(HttpResponse {
            status: 401,
            ..Default::default()
        })
    };
    let offline = || Err(openidea_plugin::Error::Failed("offline".into()));
    for answer in [refused as fn() -> Fetched, offline] {
        h.on_fetch(move |_| answer());
        assert!(connect_token().is_err());
        h.on_fetch(|_| ok(json!({})));
        assert_eq!(login_of(&h), browser);
        assert_eq!(set(), ["jira-access", "jira-refresh"]);
    }
    let h = host_with(&["jira-access", "jira-refresh"]);
    keep(1).unwrap();
    assert!(connect_token().is_err(), "`jira-auth` can't be stored");
    assert_eq!(login_of(&h), browser);
    assert!(posts(&h).is_empty(), "the working sign-in isn't revoked");

    // The new tokens have replaced the old ones in part: neither login works any more.
    let h = host_with(&SECRETS);
    keep(1).unwrap();
    let h = without_storage(h);
    assert!(keep(2).is_err());
    let h = with_storage(h);
    assert_eq!((set(), &SPEC.describe()["way"]), (vec![], &Value::Null));
    drop(h);

    let h = host_with(&SECRETS);
    keep(1).unwrap();
    let before = h.storage()["site:jira"].clone();
    let h = host_with(&["jira-auth", "jira-refresh"]);
    host::storage::set("site:jira", &before).unwrap();
    assert!(keep(2).is_err());
    assert!(set().is_empty() && !h.storage().contains_key("site:jira"));
}

#[test]
fn disconnect_revokes_then_deletes() {
    let status = |status: u16| -> Fetched {
        Ok(HttpResponse {
            status,
            body: b"done".to_vec(),
            ..Default::default()
        })
    };
    let offline = Err(openidea_plugin::Error::Failed("offline".into()));
    let raw = |revoke_url: &str| {
        let h = host_with(&SECRETS);
        SPEC.keep(
            &tokens(1),
            &Grant {
                revoke_url: revoke_url.into(),
                ..grant()
            },
        )
        .unwrap();
        h.storage()["site:jira"].clone()
    };
    let (good, foreign) = (raw(REVOKE_URL), raw("https://evil.com/revoke"));
    for (what, stored, answer, sent, warning) in [
        ("200", good.as_str(), status(200), revocations(1), None),
        ("500", &good, status(500), revocations(1), Some(W1)),
        ("offline", &good, offline, revocations(1), Some(W1)),
        ("foreign", &foreign, status(200), vec![], Some(W1)),
        ("broken", "{", status(200), vec![], Some(W1)),
    ] {
        let h = host_with(&SECRETS);
        keep(1).unwrap();
        h.set_secret("jira-auth", BASIC);
        host::storage::set("site:jira", stored).unwrap();
        h.on_fetch(move |_| answer.clone());
        assert_eq!(SPEC.disconnect().unwrap().as_deref(), warning, "{what}");
        assert_eq!(posts(&h), sent, "{what}");
        assert!(
            set().is_empty() && !h.storage().contains_key("site:jira"),
            "{what}"
        );
    }

    let h = host_with(&SECRETS);
    assert!(revoke(&BROWSER, &grant(), Some(&tokens(4))));
    assert_eq!(posts(&h), revocations(4), "tokens that were never stored");
    let echoed = Tokens {
        access: "{{secret:jira-auth}}".into(),
        ..tokens(5)
    };
    assert!(!revoke(&BROWSER, &grant(), Some(&echoed)));
    assert!(!posts(&h).iter().any(|(_, body)| body.contains("jira-auth")));
}

/// `Ok`, `Refused` or the message of `Failed`.
fn renewed(grant: &Grant) -> String {
    match renew(&BROWSER, grant) {
        Ok(()) => "Ok".into(),
        Err(Renewal::Refused) => "Refused".into(),
        Err(Renewal::Failed(f)) => f.message,
    }
}

#[test]
fn renewal_stores_the_refresh_token_first() {
    let new = || {
        ok(json!({ "access_token": format!("{ACCESS}2"), "refresh_token": format!("{REFRESH}2") }))
    };
    let h = host_with(&["jira-refresh"]);
    h.set_secret("jira-refresh", &format!("{REFRESH}1"));
    h.on_fetch(move |_| new());
    assert!(renewed(&grant()).contains("jira-access"));
    assert_eq!(value_of(&h, "jira-refresh"), format!("{REFRESH}2"));

    let h = host_with(&SECRETS);
    keep(1).unwrap();
    h.on_fetch(move |_| new());
    assert_eq!(renewed(&grant()), "Ok");
    let body = "grant_type=refresh_token&refresh_token=invented-refresh-token%2F1%2Br%3D1&client_id=client%2F1&resource=https%3A%2F%2Fmcp.atlassian.com%2Fv2%2Fmcp";
    assert_eq!(posts(&h), [(TOKEN_URL.to_owned(), body.to_owned())]);
    assert_eq!(value_of(&h, "jira-refresh"), format!("{REFRESH}2"));
    assert_eq!(value_of(&h, "jira-access"), format!("{ACCESS}2"));
}

#[test]
fn renewal_keeps_what_it_cant_replace() {
    let (access, refresh) = (format!("{ACCESS}2"), format!("{REFRESH}2"));
    let old = format!("{REFRESH}1");
    let unexpected = "Atlassian sent an unexpected response.";
    let reply = |status: u16, body: Value| -> Fetched {
        Ok(HttpResponse {
            status,
            body: body.to_string().into_bytes(),
            ..Default::default()
        })
    };
    let placeholder = "{{secret:linear-auth}}";
    for (what, answer, result, new_access) in [
        (
            "no refresh token",
            reply(200, json!({ "access_token": access })),
            "Ok",
            true,
        ),
        (
            "the old one",
            reply(200, json!({ "access_token": access, "refresh_token": old })),
            "Ok",
            true,
        ),
        (
            "placeholder",
            reply(
                200,
                json!({ "access_token": placeholder, "refresh_token": refresh }),
            ),
            unexpected,
            false,
        ),
        (
            "no access token",
            reply(200, json!({ "refresh_token": refresh })),
            unexpected,
            false,
        ),
        (
            "not JSON",
            Ok(HttpResponse {
                status: 200,
                body: b"<html>".to_vec(),
                ..Default::default()
            }),
            unexpected,
            false,
        ),
        (
            "400",
            reply(400, json!({ "error": "invalid_grant" })),
            "Refused",
            false,
        ),
        ("401", reply(401, json!({})), "Refused", false),
        ("403", reply(403, json!({})), "Refused", false),
        (
            "429",
            reply(429, json!({})),
            "Atlassian's rate limit was reached. Wait a moment and try again.",
            false,
        ),
        (
            "500",
            reply(500, json!({})),
            "Atlassian returned error 500.",
            false,
        ),
        // The host says no more than this once a request holds a secret.
        (
            "offline",
            Err(openidea_plugin::Error::Failed("offline".into())),
            "Couldn't reach Atlassian: HTTP request using secrets failed",
            false,
        ),
    ] {
        let h = host_with(&SECRETS);
        keep(1).unwrap();
        h.on_fetch(move |_| answer.clone());
        assert_eq!(renewed(&grant()), result, "{what}");
        h.on_fetch(|_| ok(json!({})));
        assert_eq!(value_of(&h, "jira-refresh"), old, "{what}");
        let n = if new_access { 2 } else { 1 };
        assert_eq!(
            value_of(&h, "jira-access"),
            format!("{ACCESS}{n}"),
            "{what}"
        );
    }

    let h = host_with(&SECRETS);
    keep(1).unwrap();
    for grant in [
        Grant {
            token_url: "https://evil.com/oauth/token".into(),
            ..grant()
        },
        Grant {
            client_id: placeholder.into(),
            ..grant()
        },
    ] {
        assert_eq!(renewed(&grant), unexpected);
    }
    assert!(h.requests().is_empty());
}

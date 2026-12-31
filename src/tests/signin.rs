use std::time::{Duration, Instant};

use super::*;
use crate::trackers::signin::{Renewal, Service, Tokens, renew, revoke};
use crate::trackers::{Browser, Failure, Grant, Moved, Site, Spec, Tracker, array, request, send};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use openidea_plugin::host;
use sha2::{Digest, Sha256};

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
        request(&jira::SPEC, &self.auth, "GET", URL.into(), None, said)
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

const METADATA: &str = "https://mcp.atlassian.com/.well-known/oauth-protected-resource/v2/mcp";
const SITES: &str = "https://mcp.atlassian.com/sites";

/// The app's own words in an error reply.
fn said(body: &Value) -> Option<String> {
    body["message"].as_str().map(str::to_owned)
}

fn sites(auth: &str) -> Result<Vec<Site>, Failure> {
    let reply = request(&jira::SPEC, auth, "GET", SITES.into(), None, said)?;
    let text = |site: &Value, key: &str| site[key].as_str().unwrap_or("").to_owned();
    Ok(array(&reply["sites"])
        .iter()
        .map(|site| Site {
            cloud_id: text(site, "cloudId"),
            name: text(site, "name"),
            address: text(site, "address"),
        })
        .collect())
}

const BROWSER: Browser = Browser {
    service: Service {
        app: "Atlassian",
        metadata: METADATA,
        resource: URL,
        hosts: &["auth.atlassian.com", "mcp.atlassian.com"],
        scopes: "read:me offline_access",
    },
    access: "jira-access",
    refresh: "jira-refresh",
    help: "Opens the browser.",
    sites,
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

#[test]
fn a_broken_login_counts_as_not_connected() {
    let h = host_with(&SECRETS);
    keep(1).unwrap();
    h.set_secret("jira-auth", BASIC);
    host::storage::set("site:jira", "{").unwrap();
    let shown = SPEC.describe();
    assert_eq!(
        (&shown["connected"], &shown["way"]),
        (&json!(false), &Value::Null)
    );
    let error = SPEC.client("5").err().map(|e| e.to_string());
    assert_eq!(error.as_deref(), Some("Connect to Jira again."));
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

const ISSUER: &str = "https://auth.atlassian.com/tenant-1";
const DISCOVERY: &str =
    "https://auth.atlassian.com/.well-known/oauth-authorization-server/tenant-1";
const AUTHORIZE: &str = "https://auth.atlassian.com/authorize";
const REGISTER: &str = "https://auth.atlassian.com/oauth/register";
const MYSELF: &str = "https://acme.atlassian.net/rest/api/3/myself";
const CODE: &str = "invented-code/1+c=";
const CLIENT_KEY: &str = "invented-client-key";
const LINEAR_KEY: &str = "invented-linear-key";
/// As the browser gets it and as the token request repeats it: the first listener of a host.
const REDIRECT: &str = "http://127.0.0.1:49153/callback";
const REDIRECT_SENT: &str = "http%3A%2F%2F127.0.0.1%3A49153%2Fcallback";
const RESOURCE_SENT: &str = "https%3A%2F%2Fmcp.atlassian.com%2Fv2%2Fmcp";
const UNEXPECTED: &str = "Atlassian sent an unexpected response.";
const M3: &str = "Sign-in timed out.";
const M5: &str = "This Atlassian account has no Jira site Boardwalk can use. Sign in with another account, or use “Use an API token instead”.";
const M8: &str = "Your company's Atlassian settings block this sign-in. Use “Use an API token instead”, or ask your admin.";

fn m2(step: &str) -> String {
    format!(
        "Jira sign-in isn't possible right now: {step}. You can use “Use an API token instead”."
    )
}

/// `code`: " (name)" or nothing.
fn m4(code: &str) -> String {
    format!(
        "Atlassian didn't confirm the sign-in{code}. Try again, or use “Use an API token instead”."
    )
}

fn replied(status: u16, body: Value) -> Fetched {
    Ok(HttpResponse {
        status,
        body: body.to_string().into_bytes(),
        ..Default::default()
    })
}

fn offline() -> Fetched {
    Err(openidea_plugin::Error::Failed("offline".into()))
}

fn discovery() -> Value {
    json!({ "issuer": ISSUER, "authorization_endpoint": AUTHORIZE, "token_endpoint": TOKEN_URL,
        "registration_endpoint": REGISTER, "revocation_endpoint": REVOKE_URL,
        "code_challenge_methods_supported": ["plain", "S256"] })
}

fn new_tokens() -> Value {
    json!({ "access_token": format!("{ACCESS}1"), "refresh_token": format!("{REFRESH}1"), "expires_in": 28800 })
}

fn site(n: u8) -> Value {
    json!({ "cloudId": format!("cloud-{n}"), "name": format!("Site {n}"), "address": format!("site-{n}.atlassian.net") })
}

/// The service lists the sites 1 to `n`.
fn listed(n: u8) -> (&'static str, Fetched) {
    let sites: Vec<Value> = (1..=n).map(site).collect();
    (SITES, ok(json!({ "sites": sites })))
}

/// What the sign-in service and the app answer when all goes well.
fn service(r: &HttpRequest) -> Fetched {
    match r.url.as_str() {
        METADATA => ok(json!({ "authorization_servers": [ISSUER] })),
        DISCOVERY => ok(discovery()),
        REGISTER => replied(
            201,
            json!({ "client_id": "client/1", "client_secret": CLIENT_KEY }),
        ),
        TOKEN_URL => ok(new_tokens()),
        SITES => listed(1).1,
        MYSELF => ok(json!({ "accountId": "u1", "displayName": "Ada" })),
        URL | REVOKE_URL => ok(json!({})),
        other => panic!("unexpected request to {other}"),
    }
}

/// `over` replaces what single addresses answer.
fn serve(h: &MockHost, over: &[(&'static str, Fetched)]) {
    let over = over.to_vec();
    h.on_fetch(move |r| {
        let special = over.iter().find(|(url, _)| r.url == *url);
        special.map_or_else(|| service(r), |(_, answer)| answer.clone())
    });
}

fn signing_host(over: &[(&'static str, Fetched)]) -> (MockHost, Main) {
    let h = host_with(&SECRETS);
    serve(&h, over);
    (h, Main::default())
}

/// A stored secret of another app, which no reply may pull into a request.
fn with_linear_key(h: &MockHost) {
    h.declare_secret("linear-auth");
    h.set_secret("linear-auth", LINEAR_KEY);
}

/// The data or the error of an op the board tab asks for.
fn ask(main: &mut Main, h: &MockHost, op: &str, args: Value) -> Result<Value, String> {
    let reply = call_on(main, h, op, args);
    match reply["error"].as_str() {
        Some(error) => Err(error.to_owned()),
        None => Ok(reply["data"].clone()),
    }
}

/// With the test's own spec: the real one gets its browser way later.
fn start(main: &mut Main) -> Result<Value, String> {
    main.signing.start(&SPEC).map_err(|e| e.to_string())
}

fn poll(main: &mut Main, h: &MockHost) -> Result<Value, String> {
    ask(main, h, "signInPoll", json!({}))
}

fn finish(main: &mut Main, h: &MockHost, args: Value) -> Result<Value, String> {
    ask(main, h, "signInFinish", args)
}

fn says(state: &str) -> Value {
    json!({ "state": state })
}

fn connected() -> Value {
    json!({ "state": "connected", "warning": null })
}

/// The question that follows `listed(3)`.
fn choice() -> Value {
    json!({ "state": "choose", "sites": [site(1), site(2), site(3)] })
}

/// A parameter as it stands in an address or a form.
fn param(text: &str, name: &str) -> String {
    let start = format!("{name}=");
    text.split(['?', '&'])
        .find_map(|part| part.strip_prefix(&start))
        .unwrap_or_else(|| panic!("no {name} in {text}"))
        .to_owned()
}

/// Starts a sign-in; returns the `state` its page carries.
fn waiting(main: &mut Main, h: &MockHost) -> String {
    assert_eq!(start(main), Ok(says("waiting")));
    param(h.opened_urls().last().unwrap(), "state")
}

/// The query the browser comes back with after the user agreed.
fn back(state: &str) -> String {
    format!("code=invented-code%2F1%2Bc%3D&state={state}")
}

/// A sign-in up to the reply that tells the form to finish it.
fn received(main: &mut Main, h: &MockHost) {
    let state = waiting(main, h);
    h.queue_loopback_query(Some(&back(&state)));
    assert_eq!(poll(main, h), Ok(says("finish")));
}

/// A sign-in up to the question which of the three sites is meant.
fn choosing(main: &mut Main, h: &MockHost) {
    received(main, h);
    assert_eq!(finish(main, h, json!({})), Ok(choice()));
}

/// How many listeners the plugin holds open: the host allows two at a time.
fn listening() -> usize {
    let free = [host::begin_loopback("probe"), host::begin_loopback("probe")];
    2 - free.iter().filter(|listener| listener.is_ok()).count()
}

fn hold_both_listeners() -> [host::Loopback; 2] {
    [(); 2].map(|()| host::begin_loopback("held").unwrap())
}

fn sent_to(h: &MockHost, url: &str) -> usize {
    h.requests().iter().filter(|r| r.url == url).count()
}

fn revoked(h: &MockHost) -> Vec<(String, String)> {
    let mut sent = posts(h);
    sent.retain(|(url, _)| url == REVOKE_URL);
    sent
}

fn nothing_stored(h: &MockHost) -> bool {
    set().is_empty() && !h.storage().contains_key("site:jira")
}

/// Everything that left the plugin for the network or the browser.
fn sent(h: &MockHost) -> Vec<String> {
    let request = |r: HttpRequest| {
        let body = String::from_utf8(r.body.unwrap_or_default()).unwrap();
        format!("{} {:?} {body}", r.url, r.headers)
    };
    let mut all: Vec<String> = h.requests().into_iter().map(request).collect();
    all.extend(h.opened_urls());
    all
}

/// Every reply and event the two surfaces got, and every stored value.
fn shown_and_stored(h: &MockHost) -> Vec<String> {
    let mut all: Vec<String> = h.tab_messages().into_iter().map(|m| m.2).collect();
    all.extend(h.view_messages().into_iter().map(|m| m.1));
    all.extend(h.storage().into_values());
    all
}

fn stored_grant(h: &MockHost) -> Value {
    serde_json::from_str(&h.storage()["site:jira"]).unwrap()
}

#[test]
fn sign_in_connects_and_stores() {
    let (h, mut main) = signing_host(&[]);
    for (tracker, error) in [
        ("linear", "Linear has no browser sign-in."),
        ("x", "Unknown task app."),
    ] {
        let asked = ask(&mut main, &h, "signIn", json!({ "tracker": tracker }));
        assert_eq!(asked, Err(error.into()));
    }
    assert!(h.requests().is_empty() && h.opened_urls().is_empty());

    let state = waiting(&mut main, &h);
    for _ in 0..2 {
        assert_eq!(poll(&mut main, &h), Ok(says("waiting")));
    }
    assert_eq!(finish(&mut main, &h, json!({})), Ok(says("idle")));
    h.queue_loopback_query(Some(&back(&state)));
    assert_eq!(poll(&mut main, &h), Ok(says("finish")));
    assert_eq!(finish(&mut main, &h, json!({})), Ok(connected()));
    let event: Value = serde_json::from_str(&h.view_messages().last().unwrap().1).unwrap();
    assert_eq!(event, json!({ "event": "changed", "op": "connect" }));
    assert_eq!(h.tasks().last().unwrap().reports.len(), 3);

    let requests = h.requests();
    let urls: Vec<&str> = requests.iter().map(|r| r.url.as_str()).collect();
    assert_eq!(urls, [METADATA, DISCOVERY, REGISTER, TOKEN_URL, SITES, URL]);
    assert!(requests.iter().all(|r| r.timeout_ms == Some(15_000)));
    let bearer = format!("Bearer {ACCESS}1");
    assert!(requests[4..].iter().all(|r| r.headers[0].1 == bearer));

    let posted = posts(&h);
    assert_eq!(
        serde_json::from_str::<Value>(&posted[0].1).unwrap(),
        json!({ "client_name": "Boardwalk for OpenIDEA", "redirect_uris": [REDIRECT],
            "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
            "token_endpoint_auth_method": "none" })
    );
    let verifier = param(&posted[1].1, "code_verifier");
    assert_eq!(
        posted[1].1,
        format!(
            "grant_type=authorization_code&code=invented-code%2F1%2Bc%3D&redirect_uri={REDIRECT_SENT}&client_id=client%2F1&code_verifier={verifier}&resource={RESOURCE_SENT}"
        )
    );
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    assert_eq!(
        h.opened_urls(),
        [format!(
            "{AUTHORIZE}?response_type=code&client_id=client%2F1&redirect_uri={REDIRECT_SENT}&scope=read%3Ame%20offline_access&state={state}&code_challenge={challenge}&code_challenge_method=S256&resource={RESOURCE_SENT}&prompt=consent"
        )]
    );
    assert!(state.len() == 43 && verifier.len() == 43 && state != verifier);

    assert_eq!(value_of(&h, "jira-access"), format!("{ACCESS}1"));
    assert_eq!(value_of(&h, "jira-refresh"), format!("{REFRESH}1"));
    assert_eq!(
        stored_grant(&h),
        json!({ "site": "site-1.atlassian.net", "cloudId": "cloud-1", "clientId": "client/1",
            "tokenUrl": TOKEN_URL, "revokeUrl": REVOKE_URL })
    );

    let before = h.requests().len();
    assert_eq!(finish(&mut main, &h, json!({})), Ok(says("idle")));
    assert_eq!(poll(&mut main, &h), Ok(says("idle")));
    assert_eq!(h.requests().len(), before);
}

#[test]
fn second_start_opens_nothing() {
    for stage in ["waiting", "finish", "choose"] {
        let (h, mut main) = signing_host(&[listed(3)]);
        match stage {
            "waiting" => drop(waiting(&mut main, &h)),
            "finish" => received(&mut main, &h),
            _ => choosing(&mut main, &h),
        }
        let requests = h.requests().len();
        let shown = if stage == "choose" {
            choice()
        } else {
            says(stage)
        };
        for _ in 0..2 {
            assert_eq!(start(&mut main), Ok(shown.clone()), "{stage}");
        }
        assert_eq!(
            (h.requests().len(), h.opened_urls().len()),
            (requests, 1),
            "{stage}"
        );
        assert_eq!(listening(), usize::from(stage == "waiting"), "{stage}");
    }
}

#[test]
fn cancel_makes_a_late_reply_harmless() {
    let (h, mut main) = signing_host(&[]);
    let state = waiting(&mut main, &h);
    let cancelled = ask(&mut main, &h, "signInCancel", json!({}));
    assert_eq!((cancelled, listening()), (Ok(Value::Null), 0));
    h.queue_loopback_query(Some(&back(&state)));
    assert_eq!(poll(&mut main, &h), Ok(says("idle")));
    assert_eq!(finish(&mut main, &h, json!({})), Ok(says("idle")));
    assert_eq!(sent_to(&h, TOKEN_URL), 0);

    let (h, mut main) = signing_host(&[listed(3)]);
    choosing(&mut main, &h);
    assert!(revoked(&h).is_empty());
    let cancelled = ask(&mut main, &h, "signInCancel", json!({}));
    assert_eq!((cancelled, revoked(&h)), (Ok(Value::Null), revocations(1)));
    assert_eq!(poll(&mut main, &h), Ok(says("idle")));
    assert!(nothing_stored(&h));
}

#[test]
fn other_ops_pause_the_listener() {
    let (h, mut main) = signing_host(&[]);
    let state = waiting(&mut main, &h);
    assert_eq!(listening(), 1);
    let shown = ask(&mut main, &h, "init", json!({})).unwrap();
    assert!(shown["trackers"].is_array(), "{shown}");
    assert_eq!(listening(), 0, "no listener stays open behind another op");
    assert_eq!((poll(&mut main, &h), listening()), (Ok(says("waiting")), 1));
    let loaded = ask(&mut main, &h, "load", json!({}));
    assert_eq!(
        (loaded, listening()),
        (Err("Choose a board first.".into()), 0)
    );

    let tasks = h.tasks().len();
    h.queue_loopback_query(Some(&back(&state)));
    assert_eq!(poll(&mut main, &h), Ok(says("finish")));
    assert_eq!(h.tasks().len(), tasks, "asking for news isn't a task");
    assert_eq!(finish(&mut main, &h, json!({})), Ok(connected()));
}

#[test]
fn sites_none_one_many() {
    let (h, mut main) = signing_host(&[listed(0)]);
    received(&mut main, &h);
    assert_eq!(finish(&mut main, &h, json!({})), Err(M5.into()));
    assert_eq!((revoked(&h), nothing_stored(&h)), (revocations(1), true));

    let (h, mut main) = signing_host(&[listed(1)]);
    received(&mut main, &h);
    let chosen = finish(&mut main, &h, json!({ "cloudId": "cloud-1" }));
    assert_eq!(chosen, Ok(connected()));
    assert_eq!(stored_grant(&h)["cloudId"], "cloud-1");

    let (h, mut main) = signing_host(&[listed(3)]);
    choosing(&mut main, &h);
    for _ in 0..2 {
        assert_eq!(poll(&mut main, &h), Ok(choice()));
        assert_eq!(finish(&mut main, &h, json!({})), Ok(choice()));
    }
    assert!(nothing_stored(&h));
    let chosen = finish(&mut main, &h, json!({ "cloudId": "cloud-2" }));
    assert_eq!(chosen, Ok(connected()));
    let grant = stored_grant(&h);
    assert_eq!(
        (&grant["cloudId"], &grant["site"]),
        (&json!("cloud-2"), &json!("site-2.atlassian.net"))
    );
    assert_eq!((sent_to(&h, TOKEN_URL), sent_to(&h, SITES)), (1, 1));
    assert!(revoked(&h).is_empty());

    let (h, mut main) = signing_host(&[listed(3)]);
    choosing(&mut main, &h);
    let chosen = finish(&mut main, &h, json!({ "cloudId": "cloud-9" }));
    assert_eq!(chosen, Err("Unknown Jira site.".into()));
    assert_eq!((revoked(&h), nothing_stored(&h)), (revocations(1), true));
    assert_eq!(poll(&mut main, &h), Ok(says("idle")));
}

#[test]
fn a_taken_port_ends_the_attempt() {
    let taken = m2("the port for the browser's answer is taken");
    let (h, mut main) = signing_host(&[]);
    let held = hold_both_listeners();
    assert_eq!(start(&mut main), Err(taken.clone()));
    assert!(h.opened_urls().is_empty() && h.requests().is_empty());
    drop(held);
    assert_eq!(poll(&mut main, &h), Ok(says("idle")));

    let (h, mut main) = signing_host(&[]);
    waiting(&mut main, &h);
    main.signing.pause();
    let held = hold_both_listeners();
    assert_eq!(poll(&mut main, &h), Err(taken));
    drop(held);
    assert_eq!(poll(&mut main, &h), Ok(says("idle")));
}

#[test]
fn timed_out_attempts_are_dropped() {
    let after = |seconds: u64| Instant::now() + Duration::from_secs(seconds);
    let text = |reply: Result<Value, openidea_plugin::Error>| reply.map_err(|e| e.to_string());
    let (h, mut main) = signing_host(&[listed(3)]);
    waiting(&mut main, &h);
    assert_eq!(text(main.signing.poll_at(after(290))), Ok(says("waiting")));
    assert_eq!(text(main.signing.poll_at(after(300))), Err(M3.into()));
    assert_eq!((poll(&mut main, &h), listening()), (Ok(says("idle")), 0));

    choosing(&mut main, &h);
    assert_eq!(text(main.signing.poll_at(after(300))), Err(M3.into()));
    assert_eq!(revoked(&h), revocations(1));
    assert_eq!(poll(&mut main, &h), Ok(says("idle")));

    choosing(&mut main, &h);
    let again = main.signing.start_at(&SPEC, after(300));
    assert_eq!(text(again), Ok(says("waiting")));
    assert_eq!((h.opened_urls().len(), revoked(&h).len()), (4, 4));
    // The revocation used up part of the call's time; the three requests after it need it again.
    assert_eq!(h.tasks().last().unwrap().reports.len(), 1);
    assert!(nothing_stored(&h));
}

#[test]
fn client_secret_goes_nowhere() {
    let (h, mut main) = signing_host(&[]);
    received(&mut main, &h);
    assert_eq!(finish(&mut main, &h, json!({})), Ok(connected()));
    assert_eq!(sent_to(&h, REGISTER), 1);
    let mut seen = sent(&h);
    seen.extend(shown_and_stored(&h));
    seen.extend(["jira-access", "jira-refresh"].map(|name| value_of(&h, name)));
    assert!(
        !seen.iter().any(|text| text.contains(CLIENT_KEY)),
        "{seen:?}"
    );
}

#[test]
fn foreign_endpoint_is_refused() {
    let unusable = m2("Atlassian's sign-in data couldn't be used");
    let mut cases = Vec::new();
    for foreign in [
        "http://auth.atlassian.com/x",
        "https://evil.com/x",
        "https://auth.atlassian.com.evil.com/x",
    ] {
        let servers = json!({ "authorization_servers": [foreign] });
        cases.push((
            format!("issuer {foreign}"),
            (METADATA, ok(servers)),
            &unusable,
        ));
        for field in [
            "authorization_endpoint",
            "token_endpoint",
            "registration_endpoint",
            "revocation_endpoint",
        ] {
            let mut found = discovery();
            found[field] = foreign.into();
            cases.push((
                format!("{field} {foreign}"),
                (DISCOVERY, ok(found)),
                &unusable,
            ));
        }
    }
    let mut plain = discovery();
    plain["code_challenge_methods_supported"] = json!(["plain"]);
    cases.push(("no S256".into(), (DISCOVERY, ok(plain)), &unusable));
    let unexpected = UNEXPECTED.to_owned();
    let filled = json!({ "client_id": "{{secret:linear-auth}}" });
    cases.push((
        "placeholder".into(),
        (REGISTER, replied(201, filled)),
        &unexpected,
    ));

    for (what, over, error) in cases {
        let (h, mut main) = signing_host(&[over]);
        with_linear_key(&h);
        assert_eq!(start(&mut main), Err(error.clone()), "{what}");
        assert!(h.opened_urls().is_empty(), "{what}");
        let ours = [METADATA, DISCOVERY, REGISTER];
        let asked = sent(&h);
        assert!(
            h.requests().iter().all(|r| ours.contains(&r.url.as_str()))
                && !asked.iter().any(|text| text.contains(LINEAR_KEY)),
            "{what}: {asked:?}"
        );
        assert_eq!(
            (listening(), poll(&mut main, &h)),
            (0, Ok(says("idle"))),
            "{what}"
        );
    }
}

#[test]
fn a_refused_start_names_the_step() {
    let unusable = m2("Atlassian's sign-in data couldn't be used");
    let unregistered = m2("Atlassian refused to register this IDE");
    let unreached = "Couldn't reach the Jira sign-in: offline.".to_owned();
    for (what, url, answer, error) in [
        ("metadata 500", METADATA, replied(500, json!({})), &unusable),
        ("metadata offline", METADATA, offline(), &unreached),
        ("server 404", DISCOVERY, replied(404, json!({})), &unusable),
        (
            "register 403",
            REGISTER,
            replied(403, json!({})),
            &unregistered,
        ),
        (
            "no client id",
            REGISTER,
            replied(201, json!({})),
            &unregistered,
        ),
        ("register offline", REGISTER, offline(), &unreached),
    ] {
        let (h, mut main) = signing_host(&[(url, answer)]);
        assert_eq!(start(&mut main), Err(error.clone()), "{what}");
        assert!(h.opened_urls().is_empty() && nothing_stored(&h), "{what}");
        assert_eq!(
            (listening(), poll(&mut main, &h)),
            (0, Ok(says("idle"))),
            "{what}"
        );
    }
}

#[test]
fn bad_redirect_stores_nothing() {
    for (query, error) in [
        ("code=abc&state=other", m4("")),
        ("code=abc", m4("")),
        ("error=access_denied&state={state}", m4(" (access_denied)")),
        ("state={state}", m4("")),
        ("code=%zz&state={state}", m4("")),
    ] {
        let (h, mut main) = signing_host(&[]);
        let state = waiting(&mut main, &h);
        h.queue_loopback_query(Some(&query.replace("{state}", &state)));
        assert_eq!(poll(&mut main, &h), Err(error), "{query}");
        assert_eq!(
            (poll(&mut main, &h), listening()),
            (Ok(says("idle")), 0),
            "{query}"
        );
        assert_eq!(
            finish(&mut main, &h, json!({})),
            Ok(says("idle")),
            "{query}"
        );
        assert!(sent_to(&h, TOKEN_URL) == 0 && nothing_stored(&h), "{query}");
    }
}

#[test]
fn placeholder_token_is_refused() {
    for field in ["access_token", "refresh_token"] {
        let mut reply = new_tokens();
        reply[field] = "{{secret:linear-auth}}".into();
        let (h, mut main) = signing_host(&[(TOKEN_URL, ok(reply))]);
        with_linear_key(&h);
        received(&mut main, &h);
        let before = h.requests().len();
        assert_eq!(
            finish(&mut main, &h, json!({})),
            Err(UNEXPECTED.into()),
            "{field}"
        );
        assert_eq!(h.requests().len(), before + 1, "{field}: the token request");
        assert!(nothing_stored(&h), "{field}");
        assert!(!sent(&h).iter().any(|text| text.contains(LINEAR_KEY)));
        assert_eq!(poll(&mut main, &h), Ok(says("idle")), "{field}");
    }
}

#[test]
fn failed_sign_in_keeps_the_old_login() {
    let unreachable = "Couldn't reach Jira: offline";
    let rejected = "Jira rejected the sign-in. Check your credentials.";
    // What fails, the error, and how often the task reported: once more than requests were sent
    // after the token reply, because the revocation is announced too.
    let failures = [
        (
            "token 400",
            TOKEN_URL,
            replied(400, json!({ "error": "invalid_grant" })),
            m4(" (invalid_grant)"),
            1,
        ),
        (
            "token 500",
            TOKEN_URL,
            replied(500, json!({})),
            "Atlassian returned error 500.".into(),
            1,
        ),
        (
            "token offline",
            TOKEN_URL,
            offline(),
            "Couldn't reach the Jira sign-in: offline.".into(),
            1,
        ),
        (
            "token without a refresh token",
            TOKEN_URL,
            ok(json!({ "access_token": format!("{ACCESS}1") })),
            m4(""),
            1,
        ),
        (
            "token without an access token",
            TOKEN_URL,
            ok(json!({ "access_token": "", "refresh_token": format!("{REFRESH}1") })),
            m4(""),
            1,
        ),
        (
            "sites 500",
            SITES,
            replied(500, json!({})),
            "Jira returned error 500.".into(),
            3,
        ),
        ("sites 403", SITES, replied(403, json!({})), M8.into(), 3),
        ("sites offline", SITES, offline(), unreachable.into(), 3),
        ("me 401", URL, replied(401, json!({})), rejected.into(), 4),
        ("me 403", URL, replied(403, json!({})), M8.into(), 4),
        ("me offline", URL, offline(), unreachable.into(), 4),
    ];
    for before in ["token", "browser", "none"] {
        for (what, url, answer, error, reports) in failures.clone() {
            let what = format!("{what} after {before}");
            let (h, mut main) = signing_host(&[]);
            let old = match before {
                "token" => connect_token().map(|_| Some(("token".into(), BASIC.to_owned()))),
                "browser" => keep(9).map(|_| Some(("browser".into(), format!("Bearer {ACCESS}9")))),
                _ => Ok(None),
            }
            .unwrap();
            serve(&h, &[(url, answer)]);
            received(&mut main, &h);
            assert_eq!(finish(&mut main, &h, json!({})), Err(error), "{what}");
            assert_eq!(h.tasks().last().unwrap().reports.len(), reports, "{what}");
            let new = if reports > 1 { revocations(1) } else { vec![] };
            assert_eq!(revoked(&h), new, "{what}");
            assert_eq!(poll(&mut main, &h), Ok(says("idle")), "{what}");
            serve(&h, &[]);
            match old {
                Some(old) => assert_eq!(login_of(&h), old, "{what}"),
                None => assert!(nothing_stored(&h), "{what}"),
            }
        }
    }
}

#[test]
fn no_reply_quotes_the_new_tokens() {
    let hidden = "<…> <…> <…> <…> <…>";
    for (url, status, escaped) in [
        (TOKEN_URL, 400, false),
        (TOKEN_URL, 200, false),
        (SITES, 400, false),
        (SITES, 200, false),
        (URL, 400, false),
        (URL, 200, false),
        (SITES, 400, true),
        (SITES, 200, true),
        (URL, 400, true),
    ] {
        let what = format!("{status} from {url}, escaped: {escaped}");
        let h = host_with(&SECRETS);
        let verifier = Rc::new(RefCell::new(String::new()));
        let seen = verifier.clone();
        h.on_fetch(move |r| {
            if r.url == TOKEN_URL {
                let form = String::from_utf8(r.body.clone().unwrap()).unwrap();
                *seen.borrow_mut() = param(&form, "code_verifier");
            }
            if r.url != url {
                return service(r);
            }
            let echo = format!(
                "<{ACCESS}1> <Bearer {ACCESS}1> <{REFRESH}1> <{CODE}> <{}>",
                seen.borrow()
            );
            let body = match (url, status) {
                (_, 400) => json!({ "error": echo, "error_description": echo, "message": echo }),
                (TOKEN_URL, _) => {
                    let mut body = new_tokens();
                    body["scope"] = echo.as_str().into();
                    body
                }
                (SITES, _) => {
                    let quoting = [1, 2].map(|n| {
                        let mut site = site(n);
                        site["name"] = echo.as_str().into();
                        site["address"] = echo.as_str().into();
                        site
                    });
                    json!({ "sites": quoting })
                }
                _ => json!({ "accountId": echo, "name": echo }),
            };
            let mut text = body.to_string();
            if escaped {
                let codes: String = echo
                    .chars()
                    .map(|c| format!("\\u{:04x}", c as u32))
                    .collect();
                text = text.replace(&echo, &codes);
            }
            Ok(HttpResponse {
                status,
                body: text.into_bytes(),
                ..Default::default()
            })
        });

        let mut main = Main::default();
        received(&mut main, &h);
        let first = finish(&mut main, &h, json!({}));
        match (url, status) {
            (SITES, 200) => {
                let quoting = [1, 2].map(|n| {
                    json!({ "cloudId": format!("cloud-{n}"), "name": hidden, "address": hidden })
                });
                let question = json!({ "state": "choose", "sites": quoting });
                assert_eq!(first, Ok(question.clone()), "{what}");
                assert_eq!(poll(&mut main, &h), Ok(question.clone()), "{what}");
                assert_eq!(start(&mut main), Ok(question), "{what}");
                let chosen = finish(&mut main, &h, json!({ "cloudId": "cloud-1" }));
                assert_eq!(chosen, Ok(connected()), "{what}");
                assert_eq!(stored_grant(&h)["site"], hidden, "{what}");
            }
            (_, 200) => assert_eq!(first, Ok(connected()), "{what}"),
            (TOKEN_URL, _) => assert_eq!(first, Err(m4("")), "{what}"),
            _ => assert_eq!(first, Err(format!("Jira: {hidden}")), "{what}"),
        }
        let verifier = verifier.borrow().clone();
        assert_eq!(verifier.len(), 43, "{what}");
        for text in shown_and_stored(&h) {
            assert!(
                !text.contains("invented") && !text.contains(&verifier),
                "{what}: {text}"
            );
        }
    }
}

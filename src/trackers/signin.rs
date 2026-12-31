//! Browser sign-in (OAuth 2.1 with PKCE): one attempt at a time ([`SignIn`]), and renewing and
//! revoking the tokens of a stored [`Grant`].

use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use openidea_plugin::{Error, HttpRequest, host};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::jira::encode;
use super::{
    Browser, Failure, Grant, Site, Spec, array, outgoing, placeholder, scrub, scrub_all, send,
    unexpected,
};

/// The service that signs the user in and answers the requests of the browser way.
pub struct Service {
    /// What the user knows it as.
    pub app: &'static str,
    /// Where its sign-in data is described.
    pub metadata: &'static str,
    /// What the tokens are for.
    pub resource: &'static str,
    /// The only hosts that may see a token.
    pub hosts: &'static [&'static str],
    pub scopes: &'static str,
}

/// Raw tokens on their way to the secret store. No `Debug`: they must not end up in a message.
pub struct Tokens {
    pub access: String,
    pub refresh: String,
}

#[cfg_attr(not(test), expect(dead_code, reason = "returned by `renew`"))]
pub enum Renewal {
    /// The sign-in is no longer valid: only signing in again helps.
    Refused,
    Failed(Failure),
}

impl From<Failure> for Renewal {
    fn from(f: Failure) -> Self {
        Self::Failed(f)
    }
}

/// Only `https://` with exactly one of the service's hosts: no port, no user name, no sub-domain.
fn allowed(service: &Service, url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .is_some_and(|host| service.hosts.contains(&host))
}

/// `url` if a token may be sent to it.
fn endpoint<'a>(service: &Service, url: &'a str) -> Result<&'a str, Failure> {
    if !allowed(service, url) {
        return Err(unexpected(service.app));
    }
    outgoing(service.app, url)
}

/// A form request; the values must be percent-encoded, except the host's placeholders.
fn post(url: &str, fields: &[(&str, &str)]) -> HttpRequest {
    let form: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut req = HttpRequest {
        method: "POST".into(),
        url: url.into(),
        ..Default::default()
    }
    .header("Accept", "application/json")
    .header("Content-Type", "application/x-www-form-urlencoded");
    req.body = Some(form.join("&").into_bytes());
    req
}

/// Replaces the stored tokens with new ones.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called when the service refuses the access token")
)]
pub fn renew(browser: &Browser, grant: &Grant) -> Result<(), Renewal> {
    let service = &browser.service;
    let app = service.app;
    let req = post(
        endpoint(service, &grant.token_url)?,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &placeholder(browser.refresh)),
            ("client_id", &encode(outgoing(app, &grant.client_id)?)),
            ("resource", &encode(service.resource)),
        ],
    );
    let reply = send(app, req, &[], |_| None).map_err(|f| match f.status {
        400 | 401 | 403 => Renewal::Refused,
        _ => Renewal::Failed(f),
    })?;
    let token = |key: &str| reply.body[key].as_str().filter(|token| !token.is_empty());
    let access = outgoing(app, token("access_token").ok_or_else(|| unexpected(app))?)?;
    // The host shows an unchanged refresh token as its placeholder: the stored one stays.
    let refresh = token("refresh_token").and_then(|token| outgoing(app, token).ok());
    // The refresh token first: the old one may be used up, and without it the sign-in is lost.
    refresh
        .map_or(Ok(()), |refresh| host::secret_set(browser.refresh, refresh))
        .and_then(|()| host::secret_set(browser.access, access))
        .map_err(|e| Renewal::Failed(Failure::new(e.to_string())))
}

/// Revokes the stored tokens, or `raw` ones that were never stored. `true`: the service confirmed both.
pub fn revoke(browser: &Browser, grant: &Grant, raw: Option<&Tokens>) -> bool {
    let service = &browser.service;
    let one = |stored: &str, raw: Option<&str>, hint: &str| -> Result<(), Failure> {
        let token = match raw {
            Some(raw) => encode(outgoing(service.app, raw)?),
            None => placeholder(stored),
        };
        let req = post(
            endpoint(service, &grant.revoke_url)?,
            &[
                ("token", &token),
                ("token_type_hint", hint),
                (
                    "client_id",
                    &encode(outgoing(service.app, &grant.client_id)?),
                ),
            ],
        );
        match send(service.app, req, raw.as_slice(), |_| None) {
            // Only the status counts; the body of a confirmation can be anything.
            Err(f) if f.status == 0 || f.status >= 400 => Err(f),
            _ => Ok(()),
        }
    };
    let refresh = one(
        browser.refresh,
        raw.map(|t| t.refresh.as_str()),
        "refresh_token",
    );
    // Also after a failure: every token that can be revoked is.
    let access = one(
        browser.access,
        raw.map(|t| t.access.as_str()),
        "access_token",
    );
    refresh.is_ok() && access.is_ok()
}

/// The name of the form's other way in, as the interface shows it.
const TOKEN_WAY: &str = "“Use an API token instead”";
const TIMED_OUT: &str = "Sign-in timed out.";
/// The path of the address the browser comes back to.
const CALLBACK: &str = "callback";
/// A poll must return long before the next one, and Cancel must never wait behind one.
const WAIT_MS: u32 = 250;
/// The parts of `finish` a task reports: token, sites, test.
const STEPS: u32 = 3;

/// The one sign-in that can be under way. It lives in memory only: a restart ends it.
#[derive(Default)]
pub struct SignIn(Option<Attempt>);

struct Attempt {
    spec: &'static Spec,
    browser: &'static Browser,
    client_id: String,
    endpoints: Endpoints,
    /// Of the first listener; every later one is bound to it again.
    port: u16,
    /// The text of the first listener, as it was registered. A later listener may spell it differently.
    redirect: String,
    deadline: Instant,
    stage: Stage,
}

struct Endpoints {
    token: String,
    revoke: String,
}

enum Stage {
    /// `loopback` is `None` while another op runs.
    Waiting {
        loopback: Option<host::Loopback>,
        state: String,
        verifier: String,
    },
    Received {
        code: String,
        verifier: String,
    },
    /// The tokens are valid, but stored nowhere yet.
    Choosing {
        tokens: Tokens,
        sites: Vec<Site>,
    },
}

fn status(state: &str) -> Value {
    json!({ "state": state })
}

fn choose(sites: &[Site]) -> Value {
    let sites: Vec<Value> = sites
        .iter()
        .map(|s| json!({ "cloudId": s.cloud_id, "name": s.name, "address": s.address }))
        .collect();
    json!({ "state": "choose", "sites": sites })
}

fn not_possible(spec: &Spec, step: &str) -> Error {
    let app = spec.name;
    format!("{app} sign-in isn't possible right now: {step}. You can use {TOKEN_WAY}.").into()
}

fn port_taken(spec: &Spec) -> Error {
    not_possible(spec, "the port for the browser's answer is taken")
}

/// `code`: the service's error name, or empty.
fn unconfirmed(service: &Service, code: &str) -> Error {
    let app = service.app;
    let code = match code {
        "" => String::new(),
        code => format!(" ({code})"),
    };
    format!("{app} didn't confirm the sign-in{code}. Try again, or use {TOKEN_WAY}.").into()
}

/// The error of a request that got no answer at all, `None` for every other failure.
fn unreached(spec: &Spec, service: &Service, f: &Failure) -> Option<Error> {
    if f.status != 0 {
        return None;
    }
    // `send` names the service; here the user reads which sign-in it was.
    let prefix = format!("Couldn't reach {}: ", service.app);
    let cause = f.message.strip_prefix(&prefix).unwrap_or(&f.message);
    let cause = cause.trim_end_matches('.');
    Some(format!("Couldn't reach the {} sign-in: {cause}.", spec.name).into())
}

/// What the user reads when the app refuses the tokens it was just given.
fn blocked(service: &Service, f: Failure) -> Error {
    let app = service.app;
    match f.status {
        403 => format!(
            "Your company's {app} settings block this sign-in. Use {TOKEN_WAY}, or ask your admin."
        )
        .into(),
        _ => f.into(),
    }
}

impl Attempt {
    fn shown(&self) -> Value {
        match &self.stage {
            Stage::Waiting { .. } => status("waiting"),
            Stage::Received { .. } => status("finish"),
            Stage::Choosing { sites, .. } => choose(sites),
        }
    }

    /// What is known of the grant before a site is chosen: enough to revoke its tokens.
    fn grant(&self) -> Grant {
        Grant {
            site: String::new(),
            cloud_id: String::new(),
            client_id: self.client_id.clone(),
            token_url: self.endpoints.token.clone(),
            revoke_url: self.endpoints.revoke.clone(),
        }
    }

    /// Tokens that were never stored are revoked, best effort. The listener closes when it is dropped.
    fn end(self) {
        if let Stage::Choosing { tokens, .. } = &self.stage {
            revoke(self.browser, &self.grant(), Some(tokens));
        }
    }

    /// Waits a moment for the browser to come back.
    fn listen(&mut self) -> Result<Value, Error> {
        let (spec, port, service) = (self.spec, self.port, &self.browser.service);
        let Stage::Waiting {
            loopback,
            state,
            verifier,
        } = &mut self.stage
        else {
            return Ok(self.shown());
        };
        let bind = || host::begin_loopback_port(CALLBACK, port).map_err(|_| port_taken(spec));
        let listener = match loopback.take() {
            Some(listener) => listener,
            None => bind()?,
        };
        let Some(query) = listener.wait(WAIT_MS)? else {
            // The host closes a listener that heard nothing; the browser must find the port open again.
            *loopback = Some(bind()?);
            return Ok(status("waiting"));
        };
        let code = code(&query, state).map_err(|name| unconfirmed(service, &name))?;
        self.stage = Stage::Received {
            code,
            verifier: std::mem::take(verifier),
        };
        Ok(status("finish"))
    }
}

impl SignIn {
    pub fn start(&mut self, spec: &'static Spec) -> Result<Value, Error> {
        self.start_at(spec, Instant::now())
    }

    /// Opens the service's consent page, unless an attempt is under way: then nothing is sent and
    /// that attempt's state is the reply.
    pub fn start_at(&mut self, spec: &'static Spec, now: Instant) -> Result<Value, Error> {
        let browser = spec
            .browser
            .as_ref()
            .ok_or_else(|| format!("{} has no browser sign-in.", spec.name))?;
        if let Some(late) = self.0.take_if(|attempt| over(attempt.deadline, now)) {
            late.end();
        }
        if let Some(attempt) = &self.0 {
            return Ok(attempt.shown());
        }
        self.0 = Some(open(spec, browser, now)?);
        Ok(status("waiting"))
    }

    pub fn poll(&mut self) -> Result<Value, Error> {
        self.poll_at(Instant::now())
    }

    /// Tells how far the attempt is. Sends nothing, unless it ends an attempt that holds tokens.
    pub fn poll_at(&mut self, now: Instant) -> Result<Value, Error> {
        // Taken out first: an attempt that fails here is not put back.
        let Some(mut attempt) = self.0.take() else {
            return Ok(status("idle"));
        };
        if over(attempt.deadline, now) {
            // Revoking can take longer than a call without a task may.
            let _task = matches!(attempt.stage, Stage::Choosing { .. })
                .then(|| host::begin_task("Boardwalk", false));
            attempt.end();
            return Err(TIMED_OUT.into());
        }
        let reply = attempt.listen()?;
        self.0 = Some(attempt);
        Ok(reply)
    }

    /// Trades the code for tokens, tests them and stores the login. `cloud_id`: the chosen site,
    /// empty if none was asked for yet.
    pub fn finish(&mut self, cloud_id: &str, task: &host::Task) -> Result<Value, Error> {
        // Taken out first, and put back only to ask for the site: every failure ends the attempt, so a
        // code is never used twice.
        let Some(attempt) = self.0.take() else {
            return Ok(status("idle"));
        };
        let mut held = Vec::new();
        let result = self.complete(attempt, cloud_id, task, &mut held);
        // The requests hide what they carry themselves. This hides every raw value of the attempt, in
        // whatever a later step brought back.
        let raw: Vec<&str> = held.iter().map(String::as_str).collect();
        match result {
            Ok(reply) => Ok(scrub_all(&raw, reply)),
            Err(e) => Err(scrub(&raw, &e.to_string()).into()),
        }
    }

    /// `held` collects every raw value this attempt has had in its hands.
    fn complete(
        &mut self,
        mut attempt: Attempt,
        cloud_id: &str,
        task: &host::Task,
        held: &mut Vec<String>,
    ) -> Result<Value, Error> {
        let (spec, browser) = (attempt.spec, attempt.browser);
        let service = &browser.service;
        let blank = attempt.grant();
        // Each report renews the time the host allows: no part sends more than three requests.
        let step = |done: u32| task.report(done, Some(STEPS), None);
        let (tokens, sites, asked) = match attempt.stage {
            // Nothing has come back that could be finished: the attempt goes on waiting.
            Stage::Waiting { .. } => {
                self.0 = Some(attempt);
                return Ok(status("idle"));
            }
            Stage::Choosing { tokens, sites } => {
                held.extend([tokens.access.clone(), tokens.refresh.clone()]);
                (tokens, sites, true)
            }
            Stage::Received { code, verifier } => {
                held.extend([code.clone(), verifier.clone()]);
                step(0);
                let tokens = exchange(spec, browser, &blank, &attempt.redirect, &code, &verifier)?;
                held.extend([tokens.access.clone(), tokens.refresh.clone()]);
                step(1);
                match (browser.sites)(&format!("Bearer {}", tokens.access)) {
                    Ok(sites) => (tokens, sites, false),
                    Err(f) => {
                        step(STEPS);
                        revoke(browser, &blank, Some(&tokens));
                        return Err(blocked(service, f));
                    }
                }
            }
        };
        let raw: Vec<&str> = held.iter().map(String::as_str).collect();
        let hide = |text: String| scrub(&raw, &text);
        let mut sites: Vec<Site> = sites
            .into_iter()
            .map(|site| Site {
                cloud_id: hide(site.cloud_id),
                name: hide(site.name),
                address: hide(site.address),
            })
            .collect();

        let site = match (cloud_id, sites.len()) {
            ("", 0) => Err(format!(
                "This {} account has no {} site Boardwalk can use. Sign in with another account, or use {TOKEN_WAY}.",
                service.app, spec.name
            )),
            ("", 1) => Ok(sites.remove(0)),
            ("", _) => {
                let reply = choose(&sites);
                if !asked {
                    attempt.deadline = deadline(Instant::now());
                }
                attempt.stage = Stage::Choosing { tokens, sites };
                self.0 = Some(attempt);
                return Ok(reply);
            }
            (id, _) => sites
                .into_iter()
                .find(|site| site.cloud_id == id)
                .ok_or_else(|| format!("Unknown {} site.", spec.name)),
        };
        // Tested before it is stored: a sign-in that doesn't work must not replace a login that does.
        let stored = site.map_err(Error::from).and_then(|site| {
            step(2);
            let grant = Grant {
                site: site.address,
                cloud_id: site.cloud_id,
                ..blank.clone()
            };
            let auth = format!("Bearer {}", tokens.access);
            (browser.open)(auth, grant.clone(), "")
                .me()
                .map_err(|f| blocked(service, f))?;
            spec.keep(&tokens, &grant)
        });
        stored
            .map(|warning| json!({ "state": "connected", "warning": warning }))
            .inspect_err(|_| {
                step(STEPS);
                revoke(browser, &blank, Some(&tokens));
            })
    }

    /// Ends the attempt; a redirect that comes later finds no listener.
    pub fn cancel(&mut self) {
        if let Some(attempt) = self.0.take() {
            attempt.end();
        }
    }

    /// Closes the listener while another op runs; the next poll binds it again.
    pub fn pause(&mut self) {
        if let Some(Attempt {
            stage: Stage::Waiting { loopback, .. },
            ..
        }) = &mut self.0
        {
            *loopback = None;
        }
    }
}

/// Registers this IDE with the service and opens its consent page. The listener is dropped, and
/// so closed, if anything fails.
fn open(spec: &'static Spec, browser: &'static Browser, now: Instant) -> Result<Attempt, Error> {
    let service = &browser.service;
    let loopback = host::begin_loopback(CALLBACK).map_err(|_| port_taken(spec))?;
    let redirect = loopback.redirect_uri();
    let port = port_of(&redirect).ok_or_else(|| port_taken(spec))?;
    let found = discover(spec, service)?;
    let client_id = register(spec, service, &found.register, &redirect)?;
    let (state, verifier) = (random()?, random()?);
    let query = [
        ("response_type", "code"),
        ("client_id", &client_id),
        ("redirect_uri", &redirect),
        ("scope", service.scopes),
        ("state", &state),
        ("code_challenge", &challenge(&verifier)),
        ("code_challenge_method", "S256"),
        ("resource", service.resource),
        ("prompt", "consent"),
    ]
    .map(|(name, value)| format!("{name}={}", encode(value)))
    .join("&");
    let joint = if found.authorize.contains('?') {
        '&'
    } else {
        '?'
    };
    let page = format!("{}{joint}{query}", found.authorize);
    // Whatever the host says about a page it can't open, it must not quote what the page carries.
    host::open_url(&page)
        .map_err(|e| scrub(&[&page, &query, &state, &client_id], &e.to_string()))?;
    Ok(Attempt {
        spec,
        browser,
        client_id,
        endpoints: Endpoints {
            token: found.token,
            revoke: found.revoke,
        },
        port,
        redirect,
        deadline: deadline(now),
        stage: Stage::Waiting {
            loopback: Some(loopback),
            state,
            verifier,
        },
    })
}

/// The port of a listener's address, which must be on this machine and end in [`CALLBACK`].
fn port_of(redirect: &str) -> Option<u16> {
    let (port, path) = redirect
        .strip_prefix("http://127.0.0.1:")?
        .split_once('/')?;
    (path == CALLBACK).then(|| port.parse().ok())?
}

/// The addresses a sign-in needs. Each has passed [`endpoint`].
struct Found {
    authorize: String,
    register: String,
    token: String,
    revoke: String,
}

/// Reads where the service signs users in: its own data names the server, the server names the rest.
fn discover(spec: &Spec, service: &Service) -> Result<Found, Error> {
    let unusable = || {
        let step = format!("{}'s sign-in data couldn't be used", service.app);
        not_possible(spec, &step)
    };
    let get = |url: &str| {
        let req = HttpRequest {
            method: "GET".into(),
            url: endpoint(service, url).map_err(|_| unusable())?.into(),
            ..Default::default()
        }
        .header("Accept", "application/json");
        send(service.app, req, &[], |_| None)
            .map(|reply| reply.body)
            .map_err(|f| unreached(spec, service, &f).unwrap_or_else(unusable))
    };
    let resource = get(service.metadata)?;
    let server = resource["authorization_servers"][0]
        .as_str()
        .and_then(described_at)
        .ok_or_else(unusable)?;
    let data = get(&server)?;
    let methods = &data["code_challenge_methods_supported"];
    if !methods.is_null() && !array(methods).iter().any(|method| method == "S256") {
        return Err(unusable());
    }
    let at = |key: &str| {
        data[key]
            .as_str()
            .and_then(|url| endpoint(service, url).ok())
            .map(str::to_owned)
            .ok_or_else(unusable)
    };
    Ok(Found {
        authorize: at("authorization_endpoint")?,
        register: at("registration_endpoint")?,
        token: at("token_endpoint")?,
        revoke: at("revocation_endpoint")?,
    })
}

/// Where the authorization server `issuer` describes itself (RFC 8414 §3.1).
fn described_at(issuer: &str) -> Option<String> {
    let rest = issuer.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = match path.trim_end_matches('/') {
        "" => String::new(),
        path => format!("/{path}"),
    };
    Some(format!(
        "https://{host}/.well-known/oauth-authorization-server{path}"
    ))
}

/// Registers this IDE as a public client. Whatever else the reply holds is dropped with it.
fn register(spec: &Spec, service: &Service, url: &str, redirect: &str) -> Result<String, Error> {
    let refused = || {
        let step = format!("{} refused to register this IDE", service.app);
        not_possible(spec, &step)
    };
    let mut req = HttpRequest {
        method: "POST".into(),
        url: url.into(),
        ..Default::default()
    }
    .header("Accept", "application/json")
    .header("Content-Type", "application/json");
    let client = json!({ "client_name": "Boardwalk for OpenIDEA", "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
        "token_endpoint_auth_method": "none" });
    req.body = Some(client.to_string().into_bytes());
    let reply = send(service.app, req, &[], |_| None)
        .map_err(|f| unreached(spec, service, &f).unwrap_or_else(refused))?;
    let id = reply.body["client_id"].as_str().filter(|id| !id.is_empty());
    Ok(outgoing(service.app, id.ok_or_else(refused)?)?.to_owned())
}

/// Trades the code for tokens. Nothing is stored here.
fn exchange(
    spec: &Spec,
    browser: &Browser,
    grant: &Grant,
    redirect: &str,
    code: &str,
    verifier: &str,
) -> Result<Tokens, Error> {
    let service = &browser.service;
    let app = service.app;
    let req = post(
        endpoint(service, &grant.token_url)?,
        &[
            ("grant_type", "authorization_code"),
            ("code", &encode(outgoing(app, code)?)),
            ("redirect_uri", &encode(redirect)),
            ("client_id", &encode(outgoing(app, &grant.client_id)?)),
            ("code_verifier", &encode(verifier)),
            ("resource", &encode(service.resource)),
        ],
    );
    let reply = send(app, req, &[code, verifier], |_| None).map_err(|f| match f.status {
        400 | 401 | 403 => unconfirmed(service, named(f.body["error"].as_str().unwrap_or(""))),
        _ => unreached(spec, service, &f).unwrap_or_else(|| f.into()),
    })?;
    let token = |key: &str| reply.body[key].as_str().filter(|token| !token.is_empty());
    let (Some(access), Some(refresh)) = (token("access_token"), token("refresh_token")) else {
        return Err(unconfirmed(service, ""));
    };
    Ok(Tokens {
        access: outgoing(app, access)?.to_owned(),
        refresh: outgoing(app, refresh)?.to_owned(),
    })
}

/// How long the user has to answer in the browser, and then to choose a site.
const LIMIT: Duration = Duration::from_secs(5 * 60);

fn deadline(from: Instant) -> Instant {
    from + LIMIT
}

fn over(deadline: Instant, now: Instant) -> bool {
    now >= deadline
}

/// The PKCE challenge of `verifier` (RFC 7636, method S256).
fn challenge(verifier: &str) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 256 bits nobody can guess, as 43 URL-safe characters. There is no weaker source to fall back on.
fn random() -> Result<String, Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| format!("Sign-in needs random numbers, and none are available: {e}."))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

/// The code in the query the browser came back with, if it answers the attempt that sent `state`.
/// The error is the service's own error name, or empty if there is none that can be shown.
fn code(query: &str, state: &str) -> Result<String, String> {
    let mut pairs = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        pairs.push((decode(name).ok_or("")?, decode(value).ok_or("")?));
    }
    let only = |name: &str| {
        let mut values = pairs.iter().filter(|(n, _)| n == name).map(|(_, v)| v);
        match (values.next(), values.next()) {
            (Some(value), None) if !value.is_empty() => Some(value.as_str()),
            _ => None,
        }
    };
    // Before anything else is read: an answer to another attempt says nothing about this one.
    if only("state") != Some(state) {
        return Err(String::new());
    }
    if let Some((_, error)) = pairs.iter().find(|(name, _)| name == "error") {
        return Err(named(error).to_owned());
    }
    only("code").map(str::to_owned).ok_or_else(String::new)
}

/// Percent-decodes a part of a query, where `+` is a space. `None` if the encoding is broken.
fn decode(part: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(part.len());
    let mut rest = part.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let digit = |b: u8| (b as char).to_digit(16);
                u8::try_from(digit(rest.next()?)? * 16 + digit(rest.next()?)?).ok()?
            }
            other => other,
        });
    }
    String::from_utf8(bytes).ok()
}

/// An error name as OAuth writes them. Any other text comes from who knows where and isn't shown.
fn named(error: &str) -> &str {
    let plain = |b: u8| b.is_ascii_lowercase() || b == b'_';
    if (1..=40).contains(&error.len()) && error.bytes().all(plain) {
        error
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_rfc_7636() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let values = [random().unwrap(), random().unwrap()];
        for value in &values {
            let safe = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
            assert!(value.len() == 43 && value.bytes().all(safe), "{value}");
        }
        assert_ne!(values[0], values[1]);
    }

    #[test]
    fn only_a_matching_redirect_gives_a_code() {
        let refused = || Err(String::new());
        let long = "a".repeat(41);
        for (query, result) in [
            ("code=abc&state=s1", Ok("abc".to_owned())),
            ("st%61te=s%31&c%6Fde=a%2Fb%2B+c%3D", Ok("a/b+ c=".into())),
            ("code=abc&state=s2", refused()),
            ("code=abc", refused()),
            ("code=abc&state=s1&state=s1", refused()),
            ("code=abc&state=", refused()),
            ("error=access_denied&state=s1", Err("access_denied".into())),
            (
                "code=abc&error=access_denied&state=s1",
                Err("access_denied".into()),
            ),
            (
                &format!("error={}&state=s1", &long[..40]),
                Err(long[..40].into()),
            ),
            (&format!("error={long}&state=s1"), refused()),
            ("error=%3Cb%3Ex&state=s1", refused()),
            ("error=access_denied&state=s2", refused()),
            ("state=s1", refused()),
            ("code=&state=s1", refused()),
            ("code=a&code=b&state=s1", refused()),
            ("code=%zz&state=s1", refused()),
            ("code=abc&state=s1&x=%4", refused()),
        ] {
            assert_eq!(code(query, "s1"), result, "{query}");
        }
        assert_eq!(
            code("code=abc&state=", ""),
            refused(),
            "no state to compare with"
        );
    }

    #[test]
    fn attempts_end_after_five_minutes() {
        let start = Instant::now();
        for (seconds, ended) in [(299, false), (300, true), (301, true)] {
            let now = start + Duration::from_secs(seconds);
            assert_eq!(over(deadline(start), now), ended, "{seconds} s");
        }
    }

    #[test]
    fn only_listed_https_hosts_are_allowed() {
        let service = Service {
            app: "App",
            metadata: "",
            resource: "",
            hosts: &["auth.atlassian.com", "mcp.atlassian.com"],
            scopes: "",
        };
        for url in [
            "https://auth.atlassian.com/oauth/token",
            "https://mcp.atlassian.com?a=b",
            "https://mcp.atlassian.com#x",
            "https://mcp.atlassian.com",
        ] {
            assert!(allowed(&service, url), "{url}");
        }
        for url in [
            "http://auth.atlassian.com/oauth/token",
            "https://auth.atlassian.com:8443/oauth/token",
            "https://auth.atlassian.com@evil.com/",
            "https://me@auth.atlassian.com/",
            "https://mcp.atlassian.com.evil.com/",
            "https://x.auth.atlassian.com/",
            "https://evil.com/https://auth.atlassian.com/",
            "https:/\\auth.atlassian.com/",
            "https://auth.atlassian.com\\@evil.com/",
            "HTTPS://auth.atlassian.com/",
            "https://",
            "",
        ] {
            assert!(!allowed(&service, url), "{url}");
        }
    }
}

//! Browser sign-in (OAuth 2.1): renewing and revoking the tokens of a stored [`Grant`].

use openidea_plugin::{HttpRequest, host};

use super::jira::encode;
use super::{Browser, Failure, Grant, outgoing, placeholder, send, unexpected};

/// The service that signs the user in and answers the requests of the browser way.
pub struct Service {
    /// What the user knows it as.
    pub app: &'static str,
    /// Where its sign-in data is described.
    #[expect(dead_code, reason = "read while signing in")]
    pub metadata: &'static str,
    /// What the tokens are for.
    #[cfg_attr(not(test), expect(dead_code, reason = "read by `renew`"))]
    pub resource: &'static str,
    /// The only hosts that may see a token.
    pub hosts: &'static [&'static str],
    #[expect(dead_code, reason = "read while signing in")]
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

#[cfg(test)]
mod tests {
    use super::*;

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

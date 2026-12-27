//! Sessions: who is signed in, held in this process's memory.
//!
//! The browser keeps 256 random bits in the `__Host-zeabur` cookie ([`crate::cookie`]).
//! The store indexes each session by the SHA-256 hash of that cookie. It keeps the user name,
//! times and limits in plain text. It seals the access and refresh tokens separately with
//! AES-256-GCM. The token type and session hash are authenticated with each token.
//! A request derives the key from the cookie with HKDF-SHA-256 ([RFC 5869] §2).
//! Only the request and any renewal it starts need the key. The store keeps neither the cookie
//! nor the key. Requests of a session that run at the same time share one client, which the store
//! refers to weakly: it goes away with the last of them.
//!
//! A copy of process memory gives no usable token from the session store for a person with
//! no request in progress. Someone who controls the process can wait for the next request.
//! HTTP and TLS libraries free buffers without overwriting them. Parts of recent requests can
//! remain until that memory is reused. Streams, terminals and unfinished work can still hold
//! credentials. The tools pod gets a copy. `after_close` uses Zeabur's service account token to
//! try to remove that copy before it waits to delete the pod.
//!
//! - **Renewal before expiry, one at a time.** A request within [`Limits::refresh_margin`] of the
//!   access token's expiry renews it with the refresh token first. Zeabur Identity rotates refresh
//!   tokens and revokes the whole family when a rotated one is used again ([rfc9700] §4.14.2), so
//!   two concurrent renewals of one session would end it: each session has its own async lock, and
//!   a request that waited on it finds the token already renewed. The renewal runs on a task of its
//!   own, so a caller that goes away (a closed connection, a timeout) cannot stop it after the
//!   issuer rotated the refresh token and before the new one is stored. Of issuer errors, only
//!   `invalid_grant` (revoked, expired, user disabled) ends the session ([rfc6749] §5.2). After any
//!   other issuer failure the session goes on with what is left of its token, the requests that
//!   waited do not ask again, and the next renewal waits five seconds.
//! - **A session that ends during its renewal is over**: the request that waited is signed out, and
//!   the new refresh token is revoked.
//! - **Idle and absolute limits** ([`Limits`]): a session unused for `idle`, or older than
//!   `absolute`, is over, whatever its tokens say [owasp-session]. Zeabur Identity says how long
//!   its refresh token lasts unused (`refresh_expires_in`: shorter for admin accounts on a shared
//!   cluster), and the session uses that when it is shorter, so a session never outlives its
//!   refresh token. Only what the person does counts as use: requests the page makes on its own
//!   while nobody uses it ([`Activity::Background`]) keep nothing alive. Expired sessions are swept
//!   ([`Sessions::sweep`]). The sweep has no cookie, so it cannot revoke a refresh token. Zeabur
//!   Identity expires it after its own idle limit.
//!
//! **One replica.** Sessions live in one process. A restart signs everyone out.
//!
//! # References
//!
//! - [owasp-session] OWASP Foundation, "Session Management Cheat Sheet," OWASP Cheat Sheet Series. <https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html>
//! - [RFC 5869] H. Krawczyk and P. Eronen, "HMAC-based Extract-and-Expand Key Derivation Function (HKDF)," RFC 5869, May 2010. <https://www.rfc-editor.org/rfc/rfc5869>
//! - [rfc6749] D. Hardt, Ed., "The OAuth 2.0 Authorization Framework," RFC 6749, IETF, Oct. 2012. <https://www.rfc-editor.org/rfc/rfc6749>
//! - [rfc9700] T. Lodderstedt, J. Bradley, A. Labunets and D. Fett, "Best Current Practice for
//!   OAuth 2.0 Security," RFC 9700, IETF, Jan. 2025. <https://www.rfc-editor.org/rfc/rfc9700>
//!
//! [RFC 5869]: https://www.rfc-editor.org/rfc/rfc5869#section-2
//! [owasp-session]: https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html
//! [rfc6749]: https://www.rfc-editor.org/rfc/rfc6749
//! [rfc9700]: https://www.rfc-editor.org/rfc/rfc9700

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use secrecy::zeroize::Zeroizing;
use secrecy::{ExposeSecret, SecretString};
use zeabur_core::crypto::{self, RandomError, equal, random_token, sha256};

use crate::client::{AuthError, OAuthClient, TokenSet};

/// The time now, in seconds since the epoch.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Makes what a request needs from an access token (in the server, a client for kube-apiserver
/// bound to it). The token is not kept otherwise.
pub type Bind<T> = Arc<dyn Fn(SecretString) -> Result<T, String> + Send + Sync>;

/// How long sessions last, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// A session not used for this long is over.
    pub idle: i64,
    /// A session this old is over, used or not.
    pub absolute: i64,
    /// An access token this close to its expiry is renewed before use.
    pub refresh_margin: i64,
}

impl Default for Limits {
    /// One hour idle and twelve hours in all, as Zeabur Identity's regular sessions and NIST
    /// SP 800-63B-4's reauthentication limits for AAL2 [sp800-63b], and renewal a minute ahead of
    /// expiry.
    ///
    /// [sp800-63b]: https://pages.nist.gov/800-63-4/sp800-63b.html
    fn default() -> Self {
        Self {
            idle: 60 * 60,
            absolute: 12 * 60 * 60,
            refresh_margin: 60,
        }
    }
}

/// How long after a failed renewal the next one waits, in seconds. Requests in between use what is
/// left of the token.
const RETRY_PAUSE: i64 = 5;

/// Who a request comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// The person did something. It keeps the session alive.
    Person,
    /// The page asked on its own while nobody used it, such as a poll. It does not.
    Background,
}

/// Turns `true` at sign-out, and closes when the session ends any other way.
pub type SignedOut = tokio::sync::watch::Receiver<bool>;

/// A credential and when it expires.
#[derive(Debug, Clone)]
pub struct Bound<T> {
    /// What [`Bind`] made of the token. Requests at the same time share it.
    pub value: Arc<T>,
    /// When the token expires, in seconds since the epoch.
    pub expires_at: i64,
}

/// What a request may use of a session.
#[derive(Debug, Clone)]
pub struct Credentials<T> {
    /// The person's user name, as the cluster gave it at sign-in.
    pub username: String,
    /// The credential.
    pub base: Bound<T>,
    /// Turns true or closes when the session ends; open terminals watch it to close.
    pub signed_out: SignedOut,
}

/// The outcome of looking a session up.
#[derive(Debug, Clone)]
pub enum Lookup<T> {
    /// Signed in.
    Active(Credentials<T>),
    /// No such session, or it is over.
    SignedOut,
    /// The access token expired and the issuer did not renew it.
    IssuerUnavailable,
}

/// Why a session could not be started.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    /// The random number generator failed.
    #[error(transparent)]
    Random(#[from] RandomError),
    /// Key derivation failed.
    #[error("cannot derive the session key")]
    Key,
}

const ACCESS: &[u8] = b"zeabur access";
const REFRESH: &[u8] = b"zeabur refresh";

struct Key(Zeroizing<[u8; 32]>);

impl Key {
    fn new(id: &str) -> Option<Self> {
        crypto::hkdf_sha256(id.as_bytes(), b"zeabur session tokens v1").map(Self)
    }

    fn seal(
        &self,
        label: &[u8],
        hash: &[u8; 32],
        token: &SecretString,
    ) -> Result<Vec<u8>, RandomError> {
        crypto::seal(
            &self.0,
            &[label, hash].concat(),
            token.expose_secret().as_bytes(),
        )
    }

    fn open(&self, label: &[u8], hash: &[u8; 32], sealed: &[u8]) -> Option<SecretString> {
        let bytes = crypto::open(&self.0, &[label, hash].concat(), sealed)?;
        Some(SecretString::from(str::from_utf8(&bytes).ok()?))
    }
}

struct State<T> {
    username: String,
    last_seen: i64,
    /// The idle limit: [`Limits::idle`], or less when the issuer said so.
    idle: i64,
    access: Vec<u8>,
    /// What [`Bind`] made of `access`, while a request holds it.
    bound: Weak<T>,
    expires_at: i64,
    refresh: Option<Vec<u8>>,
    /// No renewal before this time: the last one failed.
    retry_at: i64,
}

struct Entry<T> {
    hash: [u8; 32],
    created: i64,
    state: Mutex<State<T>>,
    /// Held while the session's token is renewed.
    renewing: tokio::sync::Mutex<()>,
    signed_out: tokio::sync::watch::Sender<bool>,
}

impl<T> Entry<T> {
    fn state(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The sessions of this process.
pub struct Sessions<T> {
    entries: Mutex<HashMap<[u8; 32], Arc<Entry<T>>>>,
    oauth: Arc<OAuthClient>,
    bind: Bind<T>,
    limits: Limits,
    clock: Clock,
}

impl<T> fmt::Debug for Sessions<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sessions")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl<T: Send + Sync + 'static> Sessions<T> {
    /// An empty store, renewing tokens through `oauth` and binding them with `bind`.
    #[must_use]
    pub fn new(oauth: Arc<OAuthClient>, bind: Bind<T>, limits: Limits, clock: Clock) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            oauth,
            bind,
            limits,
            clock,
        }
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<[u8; 32], Arc<Entry<T>>>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    /// The idle limit for a refresh token that lasts `refresh_expires_in` seconds unused.
    fn idle(&self, refresh_expires_in: Option<i64>) -> i64 {
        refresh_expires_in.map_or(self.limits.idle, |seconds| seconds.min(self.limits.idle))
    }

    /// Starts a session with the tokens from the issuer and returns the identifier for the cookie.
    ///
    /// # Errors
    ///
    /// When the identifier or key cannot be made or the tokens cannot be sealed.
    pub fn start(
        &self,
        username: String,
        access: SecretString,
        expires_in: i64,
        refresh: Option<SecretString>,
        refresh_expires_in: Option<i64>,
    ) -> Result<String, SessionError> {
        let id = random_token::<32>()?;
        let hash = sha256(id.as_bytes());
        let key = Key::new(&id).ok_or(SessionError::Key)?;
        let now = self.now();
        let entry = Arc::new(Entry {
            hash,
            created: now,
            state: Mutex::new(State {
                username,
                last_seen: now,
                idle: self.idle(refresh_expires_in),
                access: key.seal(ACCESS, &hash, &access)?,
                bound: Weak::new(),
                expires_at: now.saturating_add(expires_in),
                refresh: refresh
                    .as_ref()
                    .map(|token| key.seal(REFRESH, &hash, token))
                    .transpose()?,
                retry_at: now,
            }),
            renewing: tokio::sync::Mutex::new(()),
            signed_out: tokio::sync::watch::channel(false).0,
        });
        drop((access, refresh, key));
        self.entries().insert(hash, entry);
        Ok(id)
    }

    fn find(&self, id: &str) -> Option<Arc<Entry<T>>> {
        let hash = sha256(id.as_bytes());
        let entry = self.entries().get(&hash).cloned()?;
        equal(&entry.hash, &hash).then_some(entry)
    }

    fn over(&self, entry: &Entry<T>, now: i64) -> bool {
        let (last_seen, idle) = {
            let state = entry.state();
            (state.last_seen, state.idle)
        };
        now >= entry.created.saturating_add(self.limits.absolute)
            || now >= last_seen.saturating_add(idle)
    }

    fn end(&self, entry: &Entry<T>) {
        self.entries().remove(&entry.hash);
    }

    /// Whether the session is in the store and within its limits.
    fn live(&self, entry: &Entry<T>, now: i64) -> bool {
        self.entries().contains_key(&entry.hash) && !self.over(entry, now)
    }

    /// Whether to renew the session's token now: it is about to expire, and no renewal failed a
    /// moment ago.
    fn due(&self, entry: &Entry<T>, now: i64) -> bool {
        let (expires_at, retry_at) = {
            let state = entry.state();
            (state.expires_at, state.retry_at)
        };
        now >= expires_at.saturating_sub(self.limits.refresh_margin) && now >= retry_at
    }

    /// Checks a page navigation without opening the access token or building a client.
    /// A temporary issuer failure still lets the person load the page.
    pub async fn signed_in(self: &Arc<Self>, id: &str) -> bool {
        self.lookup(id, Activity::Person).await.is_some()
    }

    /// Renews the session when due and binds the access token, for this request and those of the
    /// session that run at the same time.
    pub async fn current(self: &Arc<Self>, id: &str, activity: Activity) -> Lookup<T> {
        let Some((entry, now)) = self.lookup(id, activity).await else {
            return Lookup::SignedOut;
        };
        let (value, username, expires_at) = {
            let mut state = entry.state();
            if now >= state.expires_at {
                return Lookup::IssuerUnavailable;
            }
            let value = state.bound.upgrade().or_else(|| {
                let token = Key::new(id)?.open(ACCESS, &entry.hash, &state.access)?;
                (self.bind)(token).ok().map(Arc::new)
            });
            if let Some(value) = &value {
                state.bound = Arc::downgrade(value);
            }
            (value, state.username.clone(), state.expires_at)
        };
        let Some(value) = value else {
            tracing::warn!(event = "session.open", "cannot use the access token");
            if let Some(refresh) = self.end_session(id) {
                self.revoke(&refresh).await;
            }
            return Lookup::SignedOut;
        };
        Lookup::Active(Credentials {
            username,
            base: Bound { value, expires_at },
            signed_out: entry.signed_out.subscribe(),
        })
    }

    /// Returns the entry and the time of the expiry check after any renewal.
    /// A person's request counts as use from when it arrives.
    async fn lookup(
        self: &Arc<Self>,
        id: &str,
        activity: Activity,
    ) -> Option<(Arc<Entry<T>>, i64)> {
        let entry = self.find(id)?;
        let now = self.now();
        if self.over(&entry, now) {
            self.end(&entry);
            return None;
        }
        if activity == Activity::Person {
            entry.state().last_seen = now;
        }
        if self.due(&entry, now) {
            let Some(key) = Key::new(id) else {
                tracing::warn!(event = "session.open", "cannot derive the session key");
                self.end(&entry);
                return None;
            };
            let (sessions, renewing) = (Arc::clone(self), Arc::clone(&entry));
            let renewal = tokio::spawn(async move { sessions.renew(&renewing, &key).await });
            if let Err(error) = renewal.await {
                tracing::error!(event = "session.renew", %error, "the renewal stopped");
            }
        }
        // Sign-out or expiry can race the renewal.
        let now = self.now();
        let expired = {
            let state = entry.state();
            now >= state.expires_at && state.refresh.is_none()
        };
        if expired || !self.live(&entry, now) {
            self.end(&entry);
            return None;
        }
        Some((entry, now))
    }

    /// Renews the token of `entry`, one renewal at a time. The requests that waited find its
    /// result in the session, a failure too.
    async fn renew(&self, entry: &Entry<T>, key: &Key) {
        let _renewing = entry.renewing.lock().await;
        let now = self.now();
        if !self.live(entry, now) || !self.due(entry, now) {
            return;
        }
        let Some(sealed) = entry.state().refresh.clone() else {
            return;
        };
        let Some(refresh) = key.open(REFRESH, &entry.hash, &sealed) else {
            tracing::warn!(event = "session.open", "cannot open the refresh token");
            self.end(entry);
            return;
        };
        match self.oauth.refresh(&refresh).await {
            Ok(tokens) => self.keep(entry, key, tokens).await,
            // RFC 6749 §5.2: the refresh token is invalid, expired or revoked. Every other error
            // is about the request, the client or the issuer.
            Err(AuthError::Refused { error, .. }) if error == "invalid_grant" => {
                tracing::info!(event = "session.renew", %error, "the issuer ended the session");
                self.end(entry);
            }
            Err(error) => {
                tracing::warn!(event = "session.renew", %error, "cannot renew the token");
                entry.state().retry_at = self.now().saturating_add(RETRY_PAUSE);
            }
        }
    }

    /// Keeps the renewed `tokens` in the session. When the session ended meanwhile, nobody else
    /// knows the new refresh token, so it is revoked here.
    async fn keep(&self, entry: &Entry<T>, key: &Key, tokens: TokenSet) {
        let access = key.seal(ACCESS, &entry.hash, &tokens.access_token);
        let refresh = tokens
            .refresh_token
            .as_ref()
            .map(|token| key.seal(REFRESH, &entry.hash, token))
            .transpose();
        if let (Ok(access), Ok(refresh)) = (access, refresh) {
            let now = self.now();
            // Sign-out removes the entry under this lock before it takes the refresh token.
            // Either it gets the new token or this task revokes it.
            let entries = self.entries();
            if entries.contains_key(&entry.hash) && !self.over(entry, now) {
                let mut state = entry.state();
                state.access = access;
                state.bound = Weak::new();
                state.expires_at = now.saturating_add(tokens.expires_in);
                state.idle = self.idle(tokens.refresh_expires_in);
                // RFC 6749 §6 permits the issuer to keep the refresh token.
                if refresh.is_some() {
                    state.refresh = refresh;
                }
                drop(state);
                return;
            }
        } else {
            tracing::warn!(event = "session.renew", "cannot seal the renewed tokens");
            self.end(entry);
        }
        if let Some(refresh) = tokens.refresh_token {
            self.revoke(&refresh).await;
        }
    }

    async fn revoke(&self, refresh: &SecretString) {
        if let Err(error) = self.oauth.revoke(refresh).await {
            tracing::warn!(event = "auth.revoke", %error, "cannot revoke the refresh token");
        }
    }

    /// Ends the session `id` and tells its watchers ([`Credentials::signed_out`]); returns its
    /// refresh token, to revoke.
    pub fn end_session(&self, id: &str) -> Option<SecretString> {
        let entry = self.find(id)?;
        self.end(&entry);
        entry.signed_out.send_replace(true);
        let sealed = entry.state().refresh.take()?;
        let refresh = Key::new(id).and_then(|key| key.open(REFRESH, &entry.hash, &sealed));
        if refresh.is_none() {
            tracing::warn!(event = "session.open", "cannot open the refresh token");
        }
        refresh
    }

    /// Removes every session that is over; returns how many remain.
    pub fn sweep(&self) -> usize {
        let now = self.now();
        let mut entries = self.entries();
        entries.retain(|_, entry| !self.over(entry, now));
        entries.len()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::time::Duration;

    use http::StatusCode;

    use super::*;
    use crate::client::{ClientConfig, ExtraRoots};
    use crate::flow::Pending;
    use crate::testing::{CLIENT_ID, CLIENT_SECRET, FakeIssuer};
    use crate::url::BaseUrl;

    const START: i64 = 1_800_000_000;

    struct Rig {
        issuer: FakeIssuer,
        oauth: Arc<OAuthClient>,
        sessions: Arc<Sessions<String>>,
        now: Arc<AtomicI64>,
    }

    impl Rig {
        async fn new(limits: Limits) -> Self {
            let issuer = FakeIssuer::start().await;
            let oauth = Arc::new(
                OAuthClient::new(ClientConfig {
                    issuer: issuer.url(),
                    public_url: BaseUrl::parse_root("http://127.0.0.1:8080").unwrap(),
                    client_id: CLIENT_ID.to_owned(),
                    client_secret: SecretString::from(CLIENT_SECRET.to_owned()),
                    issuer_tls: ExtraRoots::default().client_config().unwrap(),
                })
                .unwrap(),
            );
            let now = Arc::new(AtomicI64::new(START));
            let clock = Arc::clone(&now);
            let sessions = Arc::new(Sessions::new(
                Arc::clone(&oauth),
                Arc::new(|token: SecretString| Ok(token.expose_secret().to_owned())),
                limits,
                Arc::new(move || clock.load(Ordering::SeqCst)),
            ));
            Self {
                issuer,
                oauth,
                sessions,
                now,
            }
        }

        fn advance(&self, seconds: i64) {
            self.now.fetch_add(seconds, Ordering::SeqCst);
        }

        /// `user` signs in with a passkey; tokens from the issuer.
        async fn tokens(&self, user: &str) -> TokenSet {
            let pending = Pending::start("/".to_owned(), START).unwrap();
            let url = self.oauth.authorization_url(&pending).await.unwrap();
            let answer = self.issuer.approve(&url, user);
            let code = form_urlencoded::parse(answer.as_bytes())
                .find(|(name, _)| name == "code")
                .map(|(_, value)| value.into_owned())
                .unwrap();
            self.oauth
                .exchange(&code, pending.verifier())
                .await
                .unwrap()
        }

        async fn sign_in(&self, user: &str) -> String {
            let tokens = self.tokens(user).await;
            self.start(user, tokens)
        }

        fn start(&self, user: &str, tokens: TokenSet) -> String {
            self.sessions
                .start(
                    user.to_owned(),
                    tokens.access_token,
                    tokens.expires_in,
                    tokens.refresh_token,
                    tokens.refresh_expires_in,
                )
                .unwrap()
        }

        async fn base(&self, id: &str) -> Option<String> {
            self.lookup(id, Activity::Person).await
        }

        async fn lookup(&self, id: &str, activity: Activity) -> Option<String> {
            match self.sessions.current(id, activity).await {
                Lookup::Active(credentials) => Some(credentials.base.value.to_string()),
                Lookup::SignedOut | Lookup::IssuerUnavailable => None,
            }
        }
    }

    #[tokio::test]
    async fn no_plaintext_after_sign_in() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        check_store(&rig, &id).await;
    }

    #[tokio::test]
    async fn no_plaintext_after_renewal() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        rig.advance(590);
        check_store(&rig, &id).await;
        assert_eq!(rig.issuer.with(|r| r.refreshes), 1);
    }

    async fn check_store(rig: &Rig, id: &str) {
        let access = rig.base(id).await.unwrap();
        let entry = rig.sessions.find(id).unwrap();
        let key = Key::new(id).unwrap();
        let refresh = {
            let state = entry.state();
            key.open(REFRESH, &entry.hash, state.refresh.as_deref().unwrap())
                .unwrap()
        };
        let entries = rig.sessions.entries();
        assert!(!entries.is_empty());
        for (hash, entry) in entries.iter() {
            let state = entry.state();
            assert!(state.bound.upgrade().is_none());
            for bytes in [
                hash.as_slice(),
                entry.hash.as_slice(),
                state.username.as_bytes(),
                state.access.as_slice(),
                state.refresh.as_deref().unwrap(),
            ] {
                for secret in [
                    access.as_bytes(),
                    refresh.expose_secret().as_bytes(),
                    id.as_bytes(),
                    key.0.as_slice(),
                ] {
                    assert!(!bytes.windows(secret.len()).any(|part| part == secret));
                }
            }
        }
    }

    #[tokio::test]
    async fn requests_at_the_same_time_share_a_client_until_the_token_is_renewed() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let client = async || {
            let Lookup::Active(credentials) = rig.sessions.current(&id, Activity::Person).await
            else {
                panic!("signed out")
            };
            credentials.base.value
        };
        let (first, second) = (client().await, client().await);
        assert!(Arc::ptr_eq(&first, &second));
        rig.advance(590);
        let renewed = client().await;
        assert_ne!(renewed, first);
        drop((first, second));
        assert!(Arc::ptr_eq(&renewed, &client().await));
        let gone = Arc::downgrade(&renewed);
        drop(renewed);
        assert!(gone.upgrade().is_none());
    }

    #[tokio::test]
    async fn altered_access_ends_only_its_session() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let other = rig.sign_in("bob").await;
        rig.sessions.find(&id).unwrap().state().access[12] ^= 1;
        assert!(rig.sessions.signed_in(&id).await);
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
        assert!(rig.sessions.find(&id).is_none());
        assert!(rig.base(&other).await.is_some());
        assert_eq!(rig.issuer.with(|r| r.revocations.len()), 1);
    }

    #[tokio::test]
    async fn altered_refresh_ends_the_session_before_contacting_the_issuer() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let entry = rig.sessions.find(&id).unwrap();
        entry.state().refresh.as_mut().unwrap()[12] ^= 1;
        rig.advance(590);
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
        assert_eq!(rig.issuer.with(|r| r.refresh_attempts), 0);
        let other = rig.sign_in("bob").await;
        assert!(rig.base(&other).await.is_some());
    }

    #[tokio::test]
    async fn both_tokens_require_the_cookie_and_the_session_hash() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let other = rig.sign_in("bob").await;
        let entry = rig.sessions.find(&id).unwrap();
        let key = Key::new(&id).unwrap();
        let wrong = Key::new(&other).unwrap();
        let hash = sha256(other.as_bytes());
        let state = entry.state();
        for (label, sealed) in [
            (ACCESS, &state.access),
            (REFRESH, state.refresh.as_ref().unwrap()),
        ] {
            assert!(key.open(label, &entry.hash, sealed).is_some());
            assert!(wrong.open(label, &entry.hash, sealed).is_none());
            assert!(key.open(label, &hash, sealed).is_none());
        }
    }

    #[tokio::test]
    async fn swapped_tokens_are_refused() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let entry = rig.sessions.find(&id).unwrap();
        let refresh = entry.state().refresh.clone().unwrap();
        let access = std::mem::replace(&mut entry.state().access, refresh);
        entry.state().refresh = Some(access);
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
    }

    #[tokio::test]
    async fn sign_out_still_notifies_watchers_if_refresh_is_damaged() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let signed_out = watcher(&rig, &id).await;
        let entry = rig.sessions.find(&id).unwrap();
        entry.state().refresh.as_mut().unwrap()[12] ^= 1;
        assert!(rig.sessions.end_session(&id).is_none());
        assert!(*signed_out.borrow());
        assert!(rig.base(&id).await.is_none());
    }

    #[tokio::test]
    async fn a_client_that_cannot_be_built_ends_the_session() {
        let mut rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        Arc::get_mut(&mut rig.sessions).unwrap().bind = Arc::new(|_| Err("refused".to_owned()));
        rig.advance(590);
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
        assert!(rig.sessions.find(&id).is_none());
        assert_eq!(rig.issuer.with(|r| r.revocations.len()), 1);
    }

    #[tokio::test]
    async fn a_renewal_without_a_refresh_token_keeps_the_old_one() {
        let rig = Rig::new(Limits::default()).await;
        let tokens = rig.tokens("alice").await;
        let refresh = tokens.refresh_token.clone().unwrap();
        let id = rig.start("alice", tokens);
        let entry = rig.sessions.find(&id).unwrap();
        let key = Key::new(&id).unwrap();
        rig.sessions
            .keep(
                &entry,
                &key,
                TokenSet {
                    access_token: SecretString::from("alice:new"),
                    expires_in: 600,
                    refresh_token: None,
                    refresh_expires_in: None,
                },
            )
            .await;
        assert_eq!(rig.base(&id).await.as_deref(), Some("alice:new"));
        assert_eq!(
            rig.sessions.end_session(&id).unwrap().expose_secret(),
            refresh.expose_secret()
        );
    }

    #[tokio::test]
    async fn only_the_session_identifier_opens_the_session() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        assert_eq!(id.len(), 64);
        let Lookup::Active(credentials) = rig.sessions.current(&id, Activity::Person).await else {
            panic!("signed out")
        };
        assert_eq!(credentials.username, "alice");
        assert!(credentials.base.value.starts_with("alice:"));
        assert_eq!(credentials.base.expires_at, START + 600);

        let mut guess = id.clone().into_bytes();
        guess[0] = if guess[0] == b'a' { b'b' } else { b'a' };
        let guess = String::from_utf8(guess).unwrap();
        assert!(matches!(
            rig.sessions.current(&guess, Activity::Person).await,
            Lookup::SignedOut
        ));
        assert!(matches!(
            rig.sessions.current("", Activity::Person).await,
            Lookup::SignedOut
        ));
        assert!(!format!("{:?}", rig.sessions).contains(&id));
    }

    #[tokio::test]
    async fn the_token_is_renewed_shortly_before_it_expires() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let first = rig.base(&id).await.unwrap();
        rig.advance(600 - 61);
        assert_eq!(rig.base(&id).await.unwrap(), first);
        assert_eq!(rig.issuer.with(|r| r.refreshes), 0);
        rig.advance(2);
        let renewed = rig.base(&id).await.unwrap();
        assert_ne!(renewed, first);
        assert!(renewed.starts_with("alice:"));
        assert_eq!(rig.issuer.with(|r| r.refreshes), 1);
        // The rotated refresh token is the one used next.
        rig.advance(600);
        assert!(rig.base(&id).await.is_some());
        assert_eq!(rig.issuer.with(|r| r.refreshes), 2);
    }

    /// Zeabur Identity revokes a refresh-token family when a rotated token is used again, so
    /// concurrent requests that all find the token about to expire must renew it once between
    /// them.
    #[tokio::test]
    async fn sixty_four_concurrent_requests_renew_the_token_once() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        rig.advance(590);
        let barrier = Arc::new(tokio::sync::Barrier::new(64));
        let tasks: Vec<_> = (0..64)
            .map(|_| {
                let sessions = Arc::clone(&rig.sessions);
                let barrier = Arc::clone(&barrier);
                let id = id.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    match sessions.current(&id, Activity::Person).await {
                        Lookup::Active(credentials) => Some(credentials.base.value.to_string()),
                        Lookup::SignedOut | Lookup::IssuerUnavailable => None,
                    }
                })
            })
            .collect();
        let mut tokens = Vec::new();
        for task in tasks {
            tokens.push(task.await.unwrap().expect("still signed in"));
        }
        assert_eq!(rig.issuer.with(|r| r.refreshes), 1);
        tokens.dedup();
        assert_eq!(tokens.len(), 1);
    }

    /// A caller that goes away while the issuer answers a renewal (a closed connection, a
    /// timeout) must not lose the rotated refresh token: the old one, used again, would end the
    /// session.
    #[tokio::test]
    async fn a_caller_that_goes_away_during_a_renewal_keeps_the_session() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let hold = crate::testing::Hold::default();
        rig.issuer.with(|r| r.hold = Some(hold.clone()));
        rig.advance(590);
        tokio::select! {
            _ = rig.sessions.current(&id, Activity::Background) => panic!("the issuer answered"),
            () = hold.arrived.notified() => {}
        }
        rig.issuer.with(|r| r.hold = None);
        hold.release.notify_one();
        assert!(rig.base(&id).await.is_some());
        assert_eq!(rig.issuer.with(|r| r.refreshes), 1);
        rig.advance(600);
        assert!(rig.base(&id).await.is_some());
        assert_eq!(rig.issuer.with(|r| r.refreshes), 2);
    }

    #[tokio::test]
    async fn a_refused_renewal_ends_the_session() {
        let rig = Rig::new(Limits::default()).await;
        // A session whose refresh token the issuer has revoked since (an administrator removed
        // the person's grant, for example).
        let id = rig.sign_in("alice").await;
        let refresh = rig.sessions.end_session(&id).unwrap();
        rig.oauth.revoke(&refresh).await.unwrap();
        let tokens = TokenSet {
            access_token: SecretString::from("alice:1".to_owned()),
            expires_in: 600,
            refresh_token: Some(refresh),
            refresh_expires_in: Some(3600),
        };
        let id = rig.start("alice", tokens);
        assert!(rig.base(&id).await.is_some());
        rig.advance(590);
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
        // And it stays over.
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
        assert_eq!(rig.issuer.with(|r| r.refreshes), 0);
    }

    #[tokio::test]
    async fn an_unreachable_issuer_keeps_the_session_while_its_token_lasts() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        rig.issuer.with(|r| r.down = true);
        rig.advance(590);
        assert!(rig.base(&id).await.is_some());
        rig.advance(20);
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::IssuerUnavailable
        ));
        assert!(rig.sessions.signed_in(&id).await);
        rig.issuer.with(|r| r.down = false);
        rig.advance(RETRY_PAUSE);
        assert!(rig.base(&id).await.is_some());
    }

    /// RFC 6749 §5.2: `invalid_grant` alone says that the refresh token is no longer good.
    #[tokio::test]
    async fn only_invalid_grant_ends_the_session() {
        for (status, error) in [
            (StatusCode::TOO_MANY_REQUESTS, "slow_down"),
            (StatusCode::BAD_REQUEST, "invalid_request"),
            (StatusCode::UNAUTHORIZED, "invalid_client"),
        ] {
            let rig = Rig::new(Limits::default()).await;
            let id = rig.sign_in("alice").await;
            rig.issuer.with(|r| r.refuse = Some((status, error)));
            rig.advance(590);
            assert!(rig.base(&id).await.is_some(), "{error}");
            rig.advance(20);
            assert!(
                matches!(
                    rig.sessions.current(&id, Activity::Person).await,
                    Lookup::IssuerUnavailable
                ),
                "{error}"
            );
            rig.issuer.with(|r| r.refuse = None);
            rig.advance(RETRY_PAUSE);
            assert!(rig.base(&id).await.is_some(), "{error}");
        }

        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        rig.issuer
            .with(|r| r.refuse = Some((StatusCode::BAD_REQUEST, "invalid_grant")));
        rig.advance(590);
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
    }

    #[tokio::test]
    async fn requests_that_waited_for_a_failed_renewal_share_its_result() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        rig.issuer.with(|r| r.down = true);
        rig.advance(610);
        let barrier = Arc::new(tokio::sync::Barrier::new(64));
        let tasks: Vec<_> = (0..64)
            .map(|_| {
                let sessions = Arc::clone(&rig.sessions);
                let barrier = Arc::clone(&barrier);
                let id = id.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    sessions.current(&id, Activity::Person).await
                })
            })
            .collect();
        for task in tasks {
            assert!(matches!(task.await.unwrap(), Lookup::IssuerUnavailable));
        }
        assert_eq!(rig.issuer.with(|r| r.refresh_attempts), 1);
        rig.advance(RETRY_PAUSE);
        rig.issuer.with(|r| r.down = false);
        assert!(rig.base(&id).await.is_some());
        assert_eq!(rig.issuer.with(|r| r.refresh_attempts), 2);
    }

    /// Starts a renewal that the issuer holds, does `meanwhile`, and lets the issuer answer.
    async fn during_a_renewal(rig: &Rig, id: &str, meanwhile: impl FnOnce(&Rig)) -> Lookup<String> {
        let hold = crate::testing::Hold::default();
        rig.issuer.with(|r| r.hold = Some(hold.clone()));
        let renewal = rig.sessions.current(id, Activity::Person);
        let (outcome, ()) = tokio::join!(renewal, async {
            hold.arrived.notified().await;
            meanwhile(rig);
            hold.release.notify_one();
        });
        outcome
    }

    #[tokio::test]
    async fn a_session_that_ends_during_its_renewal_stays_over_and_the_new_token_is_revoked() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        rig.advance(590);
        let mut handed_back = None;
        let outcome = during_a_renewal(&rig, &id, |rig| {
            handed_back = rig.sessions.end_session(&id);
        })
        .await;
        assert!(matches!(outcome, Lookup::SignedOut));
        let revoked = rig.issuer.with(|r| r.revocations.clone());
        let [revoked] = revoked.as_slice() else {
            panic!("{revoked:?}")
        };
        assert_ne!(revoked, handed_back.unwrap().expose_secret());

        let id = rig.sign_in("bob").await;
        rig.advance(590);
        let outcome = during_a_renewal(&rig, &id, |rig| {
            rig.advance(Limits::default().absolute);
        })
        .await;
        assert!(matches!(outcome, Lookup::SignedOut));
        assert_eq!(rig.issuer.with(|r| r.revocations.len()), 2);
    }

    #[tokio::test]
    async fn a_request_counts_as_use_from_when_it_arrives() {
        let limits = Limits {
            idle: 600,
            ..Limits::default()
        };
        let rig = Rig::new(limits).await;
        let id = rig.sign_in("alice").await;
        rig.advance(595);
        let outcome = during_a_renewal(&rig, &id, |rig| rig.advance(10)).await;
        assert!(matches!(outcome, Lookup::Active(_)));
    }

    #[tokio::test]
    async fn idle_and_absolute_limits_end_sessions() {
        let limits = Limits {
            idle: 100,
            absolute: 250,
            refresh_margin: 60,
        };
        let rig = Rig::new(limits).await;
        let idle = rig.sign_in("alice").await;
        let busy = rig.sign_in("bob").await;
        for _ in 0..2 {
            rig.advance(90);
            assert!(rig.base(&busy).await.is_some());
        }
        assert!(matches!(
            rig.sessions.current(&idle, Activity::Person).await,
            Lookup::SignedOut
        ));
        rig.advance(90);
        // Used every 90 seconds, but older than 250.
        assert!(matches!(
            rig.sessions.current(&busy, Activity::Person).await,
            Lookup::SignedOut
        ));
    }

    #[tokio::test]
    async fn expired_sessions_are_swept() {
        let rig = Rig::new(Limits::default()).await;
        let _first = rig.sign_in("alice").await;
        rig.advance(40 * 60);
        let second = rig.sign_in("bob").await;
        assert_eq!(rig.sessions.sweep(), 2);
        rig.advance(30 * 60);
        assert_eq!(rig.sessions.sweep(), 1);
        assert!(rig.base(&second).await.is_some());
    }

    #[tokio::test]
    async fn the_idle_limit_is_the_shorter_of_its_own_and_the_refresh_tokens() {
        let rig = Rig::new(Limits::default()).await;
        let regular = rig.sign_in("alice").await;
        // An admin account on a shared cluster: its refresh token lasts 15 minutes unused.
        rig.issuer.with(|r| r.refresh_expires_in = Some(15 * 60));
        let admin = rig.sign_in("root").await;
        rig.advance(15 * 60);
        assert!(rig.base(&regular).await.is_some());
        assert!(rig.base(&admin).await.is_none());

        // An issuer that does not say keeps the session's own limit.
        rig.issuer.with(|r| r.refresh_expires_in = None);
        let quiet = rig.sign_in("carol").await;
        rig.advance(59 * 60);
        assert!(rig.base(&quiet).await.is_some());
        rig.advance(60 * 60);
        assert!(rig.base(&quiet).await.is_none());
    }

    #[tokio::test]
    async fn requests_the_page_makes_on_its_own_keep_nothing_alive() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        // A poll every minute renews the token as needed, but the session still goes idle.
        for _ in 0..59 {
            rig.advance(60);
            assert!(rig.lookup(&id, Activity::Background).await.is_some());
        }
        assert!(rig.issuer.with(|r| r.refreshes) > 0);
        rig.advance(60);
        assert!(rig.lookup(&id, Activity::Background).await.is_none());
        assert!(rig.base(&id).await.is_none());
    }

    #[tokio::test]
    async fn signing_out_ends_the_session_and_hands_back_the_refresh_token() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let refresh = rig.sessions.end_session(&id).unwrap();
        assert!(refresh.expose_secret().starts_with("refresh-"));
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
        assert!(rig.sessions.end_session(&id).is_none());
    }

    /// Whether `watcher` sees the session end: it turned `true` or closed.
    async fn ended(mut watcher: SignedOut) -> bool {
        tokio::time::timeout(Duration::from_secs(5), watcher.wait_for(|ended| *ended))
            .await
            .is_ok()
    }

    async fn watcher(rig: &Rig, id: &str) -> SignedOut {
        let Lookup::Active(credentials) = rig.sessions.current(id, Activity::Person).await else {
            panic!("signed in");
        };
        credentials.signed_out
    }

    #[tokio::test]
    async fn a_session_that_ends_without_sign_out_tells_its_watchers() {
        let limits = Limits {
            idle: 100,
            absolute: 250,
            refresh_margin: 60,
        };
        let rig = Rig::new(limits).await;
        let looked_up = rig.sign_in("alice").await;
        let looked_up_watcher = watcher(&rig, &looked_up).await;
        let swept = rig.sign_in("bob").await;
        let swept = watcher(&rig, &swept).await;
        rig.advance(100);
        assert!(matches!(
            rig.sessions.current(&looked_up, Activity::Person).await,
            Lookup::SignedOut
        ));
        assert!(ended(looked_up_watcher).await);
        assert_eq!(rig.sessions.sweep(), 0);
        assert!(ended(swept).await);

        // The issuer refuses the renewal: the refresh token was revoked since.
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("carol").await;
        let refresh = rig.sessions.end_session(&id).unwrap();
        rig.oauth.revoke(&refresh).await.unwrap();
        let tokens = TokenSet {
            access_token: SecretString::from("carol:1".to_owned()),
            expires_in: 600,
            refresh_token: Some(refresh),
            refresh_expires_in: Some(3600),
        };
        let id = rig.start("carol", tokens);
        let refused = watcher(&rig, &id).await;
        rig.advance(590);
        assert!(matches!(
            rig.sessions.current(&id, Activity::Person).await,
            Lookup::SignedOut
        ));
        assert!(ended(refused).await);
    }

    #[tokio::test]
    async fn signing_out_tells_the_watchers_of_the_session() {
        let rig = Rig::new(Limits::default()).await;
        let id = rig.sign_in("alice").await;
        let Lookup::Active(credentials) = rig.sessions.current(&id, Activity::Person).await else {
            panic!("signed in");
        };
        assert!(!*credentials.signed_out.borrow());
        rig.sessions.end_session(&id);
        assert!(*credentials.signed_out.borrow());
    }
}

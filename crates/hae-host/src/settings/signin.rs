//! `signin/start`, `signin/status`, `signin/cancel` and `signin/out` (SETTINGS-UI §8.5, ST7b and
//! ST7c): a person signs in to a server (MCP OAuth) or a forge from the page. The flows are the
//! ones the terminal has (`hae_mcp::auth::login`, `hae_forge::auth`); this module starts one,
//! answers the address to open, and says how it ended.
//!
//! **What the page is told.** The address the person opens (it holds the flow's `state` and its
//! PKCE challenge, as it must), a device flow's short code, and fixed sentences. Never a token, a
//! device code, the verifier, or a word of the server's or the forge's: every error of a flow
//! becomes one of the constants below, by the step it failed at, and nothing of it is logged.
//!
//! **Whose it is.** A flow lives in its connection's [`Served`] and is aborted with it. One runs at
//! a time in the whole host: each listens on this computer and holds a person's attention.
//!
//! **Where the token goes.** To the sign-in folders the terminal uses, bound to the exact address
//! (a server) or host (a forge). What is signed in to must be the person's own definition: a
//! project's server only after its approval, and no layer above the person's files may have changed
//! it. It is read again before the token is kept, and while a forge's flow runs the guards treat
//! that host as signed in (`[A11]`).

use std::time::Duration;

use hae_config::{ForgeConfig, McpServerConfig};
use hae_core::mcp_auth;
use hae_forge::{Forge, ForgeError, auth as forge_auth};
use hae_protocol::wire::{
    SignInHeld, SignInStartParams, SignInStartResult, SignInState, SignInStatusParams,
    SignInStatusResult, SignInTarget, SignInWhat,
};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinHandle;

use super::*;

/// Sign-ins started in a minute, in the whole host.
const STARTS_PER_MINUTE: usize = 6;
/// How long a server or a forge has to say where to sign in.
const START_WAIT: Duration = Duration::from_secs(30);
const MAX_OPEN: usize = 4096;

const NO_PLACE: &str =
    "It did not say where to sign in, or its answer cannot be used. Nothing was saved.";
const REFUSED: &str =
    "The sign-in was refused, or the answer was not for this sign-in. Nothing was saved.";
const EXPIRED: &str = "Nobody finished signing in in time. Nothing was saved.";
const CHANGED: &str = "Its settings changed while you were signing in. Nothing was saved.";
const BAD_PLACE: &str = "A sign-in is not kept here: the folder for it is inside a project, where it could be \
     shared by mistake, or other people on this computer can change it. Nothing was saved.";
const NOT_KEPT: &str = "The sign-in could not be kept on this computer. Nothing was saved.";
const GONE: &str = "This sign-in is no longer running. Start it again.";

const FILE_BROKEN: &str = "Your settings file cannot be read; it has to be fixed first.";
const MASKED: &str =
    "Another settings file changes this one, so it is not signed in to from this page.";
const REVIEW: &str = "Approve it in Review first; then sign in.";

/// One sign-in of a connection. Dropping it ends it.
pub(super) struct Flow {
    id: String,
    what: SignInWhat,
    target: String,
    end: Arc<Mutex<SignInStatusResult>>,
    task: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Flow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flow").finish_non_exhaustive()
    }
}

impl Drop for Flow {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

impl Flow {
    fn running(&self) -> bool {
        lock(&self.end).state == SignInState::Waiting
            && !self.task.as_ref().is_some_and(JoinHandle::is_finished)
    }

    fn is(&self, what: SignInWhat, id: &str) -> bool {
        self.what == what && self.target == id
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ends a flow once: the first end stands (a cancel that comes after the token was kept is late).
fn end(at: &Mutex<SignInStatusResult>, state: SignInState, message: Option<&str>) {
    let mut end = lock(at);
    if end.state == SignInState::Waiting {
        end.state = state;
        end.message = message.map(str::to_owned);
    }
}

impl Memory {
    /// The forge hosts a sign-in runs for now: the guards hold for them already (`[A11]`).
    pub(super) fn signing_in(&self) -> Vec<String> {
        (self.lock().values())
            .filter_map(|s| s.signin.as_ref())
            .filter(|f| f.what == SignInWhat::Forge && f.running())
            .map(|f| f.target.clone())
            .collect()
    }

    /// Tests: how long a sign-in waits for its person.
    #[doc(hidden)]
    pub fn set_signin_wait(&self, wait: Duration) {
        *lock(&self.signin_wait) = Some(wait);
    }
}

// ---- What is signed in to ---------------------------------------------------------------------

/// Something a person signs in to, as their settings define it now.
struct Target {
    kind: Sign,
    /// What a change of ends the flow: the definition the token would be for.
    def: Value,
}

enum Sign {
    Server(mcp_auth::Login),
    Gitea(ForgeConfig, String),
    GitHub(String),
}

/// The config of the person's own files, when a layer above them is there to change it.
fn own_files(ctx: &Ctx) -> Option<LoadedConfig> {
    let masked = (ctx.loaded.layers.iter()).any(|l| !l.origin.is_the_persons_files());
    if !masked {
        return Some(ctx.loaded.clone());
    }
    let no_project = CheckDir::new(ctx.state.as_deref()?).ok()?;
    std::fs::create_dir(no_project.0.join(".git")).ok()?;
    let options = ctx.options.as_ref()?;
    hae_config::load(&options.persons_files_only(no_project.0.clone())).ok()
}

fn server_store(ctx: &Ctx, name: &str) -> mcp_auth::Auth {
    if ctx.loaded.project_mcp_servers.contains(name) {
        mcp_auth::Auth::project(Some(&ctx.data), &ctx.loaded.project_root)
    } else {
        mcp_auth::Auth::user(Some(&ctx.data))
    }
}

/// What a token of server `name` is for.
fn server_def(loaded: &LoadedConfig, name: &str) -> Value {
    let server = serde_json::to_value(loaded.config.mcp.get(name)).unwrap_or_default();
    json!(["type", "url", "oauth", "headers"].map(|f| at(&server, &[f])))
}

/// `Err`: why it is not signed in to from the page.
fn target(
    ctx: &Ctx,
    own: Option<&LoadedConfig>,
    what: SignInWhat,
    id: &str,
) -> Result<Target, String> {
    if ctx.load_error.is_some() {
        return Err(FILE_BROKEN.to_owned());
    }
    match what {
        SignInWhat::Mcp => server_target(ctx, own, id),
        SignInWhat::Forge => forge_target(ctx, own, id),
    }
}

fn server_target(ctx: &Ctx, own: Option<&LoadedConfig>, name: &str) -> Result<Target, String> {
    let Some(server) = ctx.loaded.config.mcp.get(name) else {
        return Err("There is no server with this name any more.".to_owned());
    };
    let McpServerConfig::Remote {
        url,
        headers,
        options,
        ..
    } = server
    else {
        return Err("This server runs on this computer; it has no sign-in.".to_owned());
    };
    if (headers.keys()).any(|k| k.eq_ignore_ascii_case("authorization")) {
        return Err(
            "It uses the Authorization header you gave it instead of a sign-in.".to_owned(),
        );
    }
    let def = server_def(&ctx.loaded, name);
    let context = hae_core::TrustContext::new(&ctx.loaded);
    let state = ctx.state.as_deref();
    let approved = if ctx.loaded.project_mcp_servers.contains(name) {
        hae_core::TrustStore::open(state, &ctx.loaded.project_root)
            .approves(&context.mcp(name, server))
    } else {
        if own.is_none_or(|own| server_def(own, name) != def) {
            return Err(MASKED.to_owned());
        }
        match (&ctx.listed, ctx.user_dir.as_deref()) {
            (Some(listed), Some(dir)) if listed.contains(name) => hae_core::TrustStore::user(state)
                .approves(&context.user_mcp(name, server, &hae_config::mcp_file(dir))),
            // The list cannot be read: which file defines the server is not known.
            (None, _) => return Err(FILE_BROKEN.to_owned()),
            _ => true,
        }
    };
    if !approved {
        return Err(REVIEW.to_owned());
    }
    Ok(Target {
        kind: Sign::Server(mcp_auth::Login {
            server: name.to_owned(),
            url: url.clone(),
            oauth: options.oauth.clone(),
            auth: server_store(ctx, name),
            open: Box::new(|_| {}),
            may_keep: Box::new(|| true),
            paste: None,
            timeout: mcp_auth::LOGIN_TIMEOUT,
        }),
        def,
    })
}

fn forge_target(ctx: &Ctx, own: Option<&LoadedConfig>, host: &str) -> Result<Target, String> {
    let config = ctx.loaded.config.forge.get(host);
    let known = config.is_some() || host == "github.com";
    if !known || !forge_auth::safe_name(host) {
        return Err("There is no forge with this name any more.".to_owned());
    }
    if own.is_none_or(|own| own.config.forge.get(host) != config) {
        return Err(MASKED.to_owned());
    }
    let config = config.cloned().unwrap_or_default();
    if config.token_env.is_some() {
        return Err("It uses a token of this computer instead of a sign-in.".to_owned());
    }
    let def = json!(config);
    let is = |kind: &str| (config.kind.as_deref()).is_some_and(|k| k.eq_ignore_ascii_case(kind));
    let app = |id: Option<String>| {
        id.filter(|c| !c.trim().is_empty())
            .ok_or("It needs its sign-in app first.".to_owned())
    };
    let kind = if is("gitea") {
        let id = app(config.client_id.clone())?;
        Sign::Gitea(config, id)
    } else if is("github") || (config.kind.is_none() && host == "github.com") {
        let id = app(hae_forge::github::client_id(host, Some(&config)))?;
        Sign::GitHub(id)
    } else {
        return Err("Haecceity cannot sign in to this kind of forge yet.".to_owned());
    };
    Ok(Target { kind, def })
}

/// `settings/get`'s list: each server at an address, `github.com` and each forge.
pub(super) fn sign_ins(ctx: &Ctx) -> Vec<SignInTarget> {
    let own = own_files(ctx);
    let row = |what, id: &str, held| SignInTarget {
        what,
        id: id.to_owned(),
        held,
        why: target(ctx, own.as_ref(), what, id).err(),
    };
    let mut all = Vec::new();
    for (name, server) in &ctx.loaded.config.mcp {
        let McpServerConfig::Remote { url, options, .. } = server else {
            continue;
        };
        let store = server_store(ctx, name);
        let held = match mcp_auth::load(&store, &mcp_auth::resource_of(url)) {
            None => SignInHeld::None,
            Some((_, r))
                if !r.needs_login && r.oauth_key == mcp_auth::oauth_key(&options.oauth) =>
            {
                SignInHeld::SignedIn
            }
            Some(_) => SignInHeld::Again,
        };
        all.push(row(SignInWhat::Mcp, name, held));
    }
    let mut hosts: BTreeSet<&str> = ctx.loaded.config.forge.keys().map(String::as_str).collect();
    hosts.insert("github.com");
    for host in hosts {
        let files = || {
            std::fs::read_dir(ctx.data.join(forge_auth::AUTH_DIR).join(host))
                .is_ok_and(|mut d| d.next().is_some())
        };
        let held = match forge_auth::load(&ctx.data, host) {
            Some(t) if !t.refused => SignInHeld::SignedIn,
            Some(_) => SignInHeld::Again,
            // The guards count such a folder as a sign-in, so Sign out must be there for it.
            None if files() => SignInHeld::Again,
            None => SignInHeld::None,
        };
        all.push(row(SignInWhat::Forge, host, held));
    }
    all
}

// ---- The address ------------------------------------------------------------------------------

/// What the page shows and opens.
struct Shown {
    open: String,
    address: String,
    elsewhere: Option<String>,
    receiver: Option<String>,
    code: Option<String>,
    wait: Duration,
}

fn authority(url: &url::Url) -> Option<String> {
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

/// Who may be opened over plain HTTP.
fn loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d == "localhost",
        Some(url::Host::Ipv4(a)) => a.is_loopback(),
        Some(url::Host::Ipv6(a)) => a.is_loopback(),
        None => false,
    }
}

/// `open` as the page may show and open it, for something at `own`; `None`: it is not opened. The
/// parser's own spelling is used for both (a look-alike name reads `xn--…`).
fn shown(open: &str, own: &str) -> Option<Shown> {
    let url = url::Url::parse(open).ok()?;
    let own = url::Url::parse(own).ok()?;
    let safe = url.scheme() == "https" || (url.scheme() == "http" && loopback(&url));
    let no_user = url.username().is_empty() && url.password().is_none();
    // A server elsewhere does not send a person's browser to a program of this computer.
    let away = mcp_auth::this_computer(&url) && !mcp_auth::this_computer(&own);
    if !safe || !no_user || away || url.as_str().len() > MAX_OPEN {
        return None;
    }
    let host = authority(&url)?;
    Some(Shown {
        address: format!("{}://{host}{}", url.scheme(), url.path()),
        elsewhere: (authority(&own)? != host).then_some(host),
        open: url.into(),
        receiver: None,
        code: None,
        wait: Duration::ZERO,
    })
}

/// A device flow's code, as a person can type it.
fn code_ok(code: &str) -> bool {
    (4..=32).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

// ---- The flows --------------------------------------------------------------------------------

/// Hands the address to `signin/start`, once; one that is not opened ends the flow.
struct Opened {
    tx: Mutex<Option<oneshot::Sender<Shown>>>,
    bad: Notify,
    own: String,
    wait: Duration,
}

impl Opened {
    /// A server's page: with what it wrote of the address and where the token is traded.
    fn say_of(&self, opening: &mcp_auth::Opening<'_>) {
        self.send(opening.url, |s| {
            s.address = opening.theirs.to_owned();
            s.receiver = mcp_auth::receiver(opening, &self.own);
        });
    }

    fn say(&self, open: &str) {
        self.send(open, |_| {});
    }

    fn send(&self, open: &str, more: impl FnOnce(&mut Shown)) {
        match (shown(open, &self.own), lock(&self.tx).take()) {
            (Some(mut s), Some(tx)) => {
                more(&mut s);
                s.wait = self.wait;
                let _ = tx.send(s);
            }
            _ => self.bad.notify_one(),
        }
    }

    /// The sentence of a flow that failed: before its address, or after.
    fn why(&self) -> &'static str {
        if lock(&self.tx).is_some() {
            NO_PLACE
        } else {
            REFUSED
        }
    }
}

type Fixed = &'static str;

async fn run(
    slots: Slots,
    what: SignInWhat,
    id: String,
    t: Target,
    wait: Option<Duration>,
    tx: oneshot::Sender<Shown>,
) -> Result<(), Fixed> {
    let changed = {
        let (slots, id, def) = (slots.clone(), id.clone(), t.def.clone());
        move || {
            let ctx = Ctx::new(&slots);
            let now = target(&ctx, own_files(&ctx).as_ref(), what, &id);
            now.map_or(true, |now| now.def != def)
        }
    };
    let test = hae_forge::test_url();
    let base = |id: &str| test.clone().unwrap_or_else(|| forge_auth::oauth_base(id));
    let opened = |tx, own: &str, wait: Duration| {
        Arc::new(Opened {
            tx: Mutex::new(Some(tx)),
            bad: Notify::new(),
            own: own.to_owned(),
            wait,
        })
    };
    let data = slots.host().data_dir().to_path_buf();
    let keep = async |login: String, token| {
        if changed() {
            return Err(CHANGED);
        }
        let token = forge_auth::stored(&id, &login, token, now_ms() / 1000);
        forge_auth::save_signed_in(&data, &token)
            .await
            .map(|_| ())
            .map_err(|_| NOT_KEPT)
    };
    match t.kind {
        Sign::Server(mut login) => {
            let wait = wait.unwrap_or(login.timeout);
            let o = opened(tx, &login.url, wait);
            let say = o.clone();
            login.open = Box::new(move |opening| say.say_of(opening));
            login.may_keep = Box::new(move || !changed());
            tokio::select! {
                r = tokio::time::timeout(wait, mcp_auth::login(login)) => {
                    r.map_err(|_| EXPIRED)?.map_err(|e| match e {
                        mcp_auth::AuthError::NotKept(_) => NOT_KEPT,
                        mcp_auth::AuthError::Changed => CHANGED,
                        _ => o.why(),
                    })?;
                }
                () = o.bad.notified() => return Err(NO_PLACE),
            }
            Ok(())
        }
        Sign::Gitea(config, client_id) => {
            let wait = wait.unwrap_or(forge_auth::LOGIN_TIMEOUT);
            let base = base(&id);
            let o = opened(tx, &base, wait);
            let rule = hae_forge::host::rule(&id, Some(&config)).map_err(|_| NO_PLACE)?;
            let login = forge_auth::PkceLogin {
                base,
                client_id,
                rule: rule.clone(),
                timeout: wait,
            };
            let flow = async {
                let token = forge_auth::gitea_login(&login, |a| o.say(a), None)
                    .await
                    .map_err(|_| o.why())?;
                let api = test.as_ref().map(|t| format!("{t}/api/v1"));
                let who = hae_forge::gitea::Gitea::new(&id, api)
                    .with_rule(rule)
                    .with_token(Some(token.access_token.clone()))
                    .whoami()
                    .await
                    .map_err(|_| REFUSED)?;
                keep(who.login, token).await
            };
            tokio::select! {
                r = tokio::time::timeout(wait, flow) => r.map_err(|_| EXPIRED)?,
                () = o.bad.notified() => Err(NO_PLACE),
            }
        }
        Sign::GitHub(client_id) => {
            let base = base(&id);
            let mut code = (forge_auth::request_code(&base, &client_id, forge_auth::GITHUB_SCOPES))
                .await
                .map_err(|_| NO_PLACE)?;
            code.expires_in = code.expires_in.min(forge_auth::DEVICE_MAX_SECS);
            let wait = wait.unwrap_or(Duration::from_secs(code.expires_in));
            // The forge's page is the forge's: never another host's.
            let own = forge_auth::oauth_base(&id);
            let mut s = shown(&code.verification_uri, &own)
                .filter(|s| s.elsewhere.is_none() && code_ok(&code.user_code))
                .ok_or(NO_PLACE)?;
            s.code = Some(code.user_code.clone());
            s.wait = wait;
            let _ = tx.send(s);
            let flow = async {
                let token =
                    (forge_auth::poll(&base, &client_id, &code))
                        .await
                        .map_err(|e| match e {
                            ForgeError::Failed(why) if why == forge_auth::CODE_EXPIRED => EXPIRED,
                            _ => REFUSED,
                        })?;
                let who = hae_forge::github::GitHub::new(&id, test.clone())
                    .with_token(Some(token.access_token.clone()))
                    .whoami()
                    .await
                    .map_err(|_| REFUSED)?;
                keep(who.login, token).await
            };
            tokio::time::timeout(wait, flow)
                .await
                .map_err(|_| EXPIRED)?
        }
    }
}

// ---- The verbs --------------------------------------------------------------------------------

fn person(slots: &Slots, conn: &str) -> Result<(), RpcError> {
    gate::settings_write(&slots.conn_info(conn)?).map_err(gate::settings_error)
}

/// The settings path of a target, and its id as the config names it.
fn named(p: SignInStartParams) -> (SignInWhat, String, [String; 2]) {
    let (map, id) = match p.what {
        SignInWhat::Mcp => ("mcp", p.id),
        SignInWhat::Forge => ("forge", p.id.to_ascii_lowercase()),
    };
    (p.what, id.clone(), [map.to_owned(), id])
}

fn too_many(message: &str) -> RpcError {
    refuse(SettingsRefusal::TooMany, message)
}

/// `signin/start`: starts the flow and answers the address to open once it is known.
pub async fn signin_start(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    person(slots, conn)?;
    let (what, id, path) = named(parse(params)?);
    let ctx = Ctx::new(slots);
    ctx.writable()?;
    let t = target(&ctx, own_files(&ctx).as_ref(), what, &id).map_err(|why| never(&path, &why))?;
    // T92-005: said before the person signs in, not after.
    let folder = match what {
        SignInWhat::Mcp => hae_core::mcp_auth::AUTH_DIR,
        SignInWhat::Forge => forge_auth::AUTH_DIR,
    };
    hae_config::secrets::private_folder(&ctx.data.join(folder), &[&ctx.loaded.project_root])
        .map_err(|_| never(&path, BAD_PLACE))?;
    drop(ctx);
    let memory = slots.host().settings();
    let flow = random_id()?;
    let state = Arc::new(Mutex::new(SignInStatusResult {
        state: SignInState::Waiting,
        message: None,
    }));
    let (tx, rx) = oneshot::channel();
    let wait = *lock(&memory.signin_wait);
    {
        let mut conns = memory.lock();
        if (conns.values()).any(|s| s.signin.as_ref().is_some_and(Flow::running)) {
            return Err(too_many(
                "another sign-in is running; finish it or cancel it first",
            ));
        }
        let mut starts = lock(&memory.signins);
        let now = Instant::now();
        if !gate::settings_rate(&mut starts, STARTS_PER_MINUTE, now) {
            return Err(too_many("too many sign-ins at once; wait a moment"));
        }
        starts.push_back(now);
        let (at, slots, id_) = (state.clone(), slots.clone(), id.clone());
        let task = tokio::spawn(async move {
            let host = slots.clone();
            match run(slots, what, id_.clone(), t, wait, tx).await {
                Ok(()) => {
                    end(&at, SignInState::Done, None);
                    said(&host, "signed in to", &id_);
                }
                Err(why) => end(&at, SignInState::Failed, Some(why)),
            }
        });
        conns.entry(conn.to_owned()).or_default().signin = Some(Flow {
            id: flow.clone(),
            what,
            target: id,
            end: state.clone(),
            task: Some(task),
        });
    }
    // The connection closed meanwhile: its `forget` may have come before the flow was there.
    if let Err(e) = slots.conn_info(conn) {
        memory.forget(conn);
        return Err(e);
    }
    let shown = match tokio::time::timeout(START_WAIT, rx).await {
        Ok(shown) => shown.ok(),
        Err(_) => {
            stop(slots, conn, &flow, SignInState::Failed, Some(NO_PLACE)).await;
            None
        }
    };
    let mut result = SignInStartResult {
        flow,
        open: None,
        address: None,
        elsewhere: None,
        receiver: None,
        code: None,
        expires_ms: 0,
    };
    if let Some(s) = shown {
        result.open = Some(s.open);
        result.address = Some(s.address);
        result.elsewhere = s.elsewhere;
        result.receiver = s.receiver;
        result.code = s.code;
        result.expires_ms = now_ms() + s.wait.as_millis() as u64;
    }
    to_value(result)
}

fn said(slots: &Slots, what: &str, id: &str) {
    let time = chrono::Local::now().format("%H:%M");
    let line = format!("settings: {what} {} on the web page, {time}", visible(id));
    slots.host().settings().say(line);
}

/// Aborts a flow of this connection, waits until it is over, then says how it ended.
async fn stop(slots: &Slots, conn: &str, id: &str, state: SignInState, message: Option<&str>) {
    let found = slots.host().settings().with(conn, |s| {
        let flow = s.signin.as_mut().filter(|f| f.id == id)?;
        Some((flow.end.clone(), flow.task.take()))
    });
    let Some((at, task)) = found else { return };
    if let Some(task) = task {
        task.abort();
        let _ = task.await;
    }
    end(&at, state, message);
}

/// `signin/status`: how a flow of this connection stands.
pub async fn signin_status(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    person(slots, conn)?;
    let SignInStatusParams { flow } = parse(params)?;
    let failed = |why: &str| SignInStatusResult {
        state: SignInState::Failed,
        message: Some(why.to_owned()),
    };
    to_value(slots.host().settings().with(conn, |s| {
        let Some(f) = s.signin.as_ref().filter(|f| f.id == flow) else {
            return failed(GONE);
        };
        let running = f.running();
        let end = lock(&f.end).clone();
        // The task is gone and said nothing: it panicked.
        if end.state == SignInState::Waiting && !running {
            return failed(NOT_KEPT);
        }
        end
    }))
}

/// `signin/cancel`: ends a flow of this connection. One that is over, or another's, is left alone.
pub async fn signin_cancel(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    person(slots, conn)?;
    let SignInStatusParams { flow } = parse(params)?;
    stop(slots, conn, &flow, SignInState::Cancelled, None).await;
    to_value(Empty {})
}

/// `signin/out`: forgets the sign-in kept for a server or a forge, as the terminal's `logout`.
pub async fn signin_out(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    person(slots, conn)?;
    let (what, id, path) = named(parse(params)?);
    let memory = slots.host().settings();
    if (memory.lock().values())
        .any(|s| (s.signin.as_ref()).is_some_and(|f| f.running() && f.is(what, &id)))
    {
        return Err(too_many("a sign-in to it is running; cancel it first"));
    }
    let ctx = Ctx::new(slots);
    let done = match what {
        SignInWhat::Mcp => match ctx.loaded.config.mcp.get(&id) {
            Some(McpServerConfig::Remote { url, .. }) => {
                mcp_auth::logout(&server_store(&ctx, &id), &mcp_auth::resource_of(url))
            }
            _ => return Err(never(&path, "There is no server with this name any more.")),
        },
        SignInWhat::Forge => forge_auth::logout(&ctx.data, &id),
    };
    done.map_err(|_| file_refused("the sign-in could not be removed from this computer"))?;
    said(slots, "signed out of", &id);
    to_value(Empty {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_is_shown_whole_and_another_host_is_named() {
        let own = "https://mcp.example.com/mcp";
        let s = shown("https://mcp.example.com/authorize?state=s&x=1", own).unwrap();
        assert_eq!(s.address, "https://mcp.example.com/authorize");
        assert_eq!(s.elsewhere, None);
        assert!(s.open.starts_with(&s.address));
        let s = shown("https://login.example.net/a?state=s", own).unwrap();
        assert_eq!(s.elsewhere.as_deref(), Some("login.example.net"));
        // The same name at another port is another program.
        let s = shown("https://mcp.example.com:8443/a", own).unwrap();
        assert_eq!(s.elsewhere.as_deref(), Some("mcp.example.com:8443"));
        // A look-alike name is shown as what it is.
        let s = shown("https://mcp.ex\u{430}mple.com/a", own).unwrap();
        assert!(s.address.starts_with("https://mcp.xn--"), "{}", s.address);
        assert!(s.elsewhere.unwrap().contains("xn--"));
    }

    #[test]
    fn an_address_that_is_not_a_sign_in_page_is_not_opened() {
        let own = "https://mcp.example.com/mcp";
        for bad in [
            "http://mcp.example.com/authorize",
            "https://mcp.example.com@evil.example/authorize",
            "https://user:pw@mcp.example.com/authorize",
            "javascript:alert(1)",
            "data:text/html,hello",
            "file:///etc/passwd",
            "http://127.0.0.1:3000/authorize",
            "https://localhost/authorize",
            "not an address",
        ] {
            assert!(shown(bad, own).is_none(), "{bad}");
        }
        let long = format!("https://mcp.example.com/{}", "a".repeat(MAX_OPEN));
        assert!(shown(&long, own).is_none());
        assert!(
            shown(
                "http://127.0.0.1:3000/authorize",
                "http://127.0.0.1:4000/mcp"
            )
            .is_some()
        );
    }

    /// T92: a server elsewhere sends the browser to this computer by another spelling of it.
    #[test]
    fn t92_no_spelling_of_this_computer_is_opened_for_a_server_elsewhere() {
        let own = "https://mcp.example.com/mcp";
        let opened: Vec<&str> = [
            "https://2130706433/a",
            "https://0177.0.0.1/a",
            "https://127.1/a",
            "https://0.0.0.0:3000/a",
            "https://[::]:3000/a",
            "https://[::ffff:127.0.0.1]:3000/a",
            "https://localhost.:3000/a",
            "https://app.localhost:3000/a",
        ]
        .into_iter()
        .filter(|local| shown(local, own).is_some())
        .collect();
        assert!(opened.is_empty(), "opened: {opened:?}");
    }

    #[test]
    fn a_code_is_only_what_a_person_types() {
        assert!(code_ok("WDJB-MJHT"));
        for bad in [
            "",
            "abc",
            "go to evil.example",
            "WDJB\n",
            "<b>x</b>",
            &"A".repeat(33),
        ] {
            assert!(!code_ok(bad), "{bad:?}");
        }
    }
}

//! `--live` の中継の契約テスト（R-PAGE-PROXY）。開発サーバの代わりに、受け取った要求を
//! 返す最小のサーバを相手にする。

#![expect(
    clippy::unwrap_used,
    reason = "#[test] の外の補助関数も、失敗をそのままテストの失敗として見せる"
)]

use std::borrow::Cow;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kemi_core::domain::review::ReviewMeta;
use kemi_core::session::{FilesWrite, PageSnapshot, SessionError, SessionState, SnapshotKind};
use kemi_core::source::{FileContent, ReviewSource, SourceError};
use kemi_server::{
    Asset, Assets, LiveParams, LiveTarget, Notice, NoticeSink, ServeParams, SessionSink,
    StoredSession, WatchedView, serve,
};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

mod common;
use common::http;

const RELAY: &str = "relay-secret";
const MOCK_SECRET: &str = "mock-secret";

struct EmptySource;

impl ReviewSource for EmptySource {
    fn content_side(
        &self,

        file_id: &str,

        side: kemi_core::domain::review::Side,
    ) -> Result<Option<Vec<u8>>, SourceError> {
        Ok(self.content(file_id)?.into_side(side))
    }

    fn review(&self) -> Result<ReviewMeta, SourceError> {
        Ok(ReviewMeta {
            title: "Live review of the test page".to_string(),
            subtitle: String::new(),
            meta: serde_json::Value::Null,
            groups: Vec::new(),
            approval: Vec::new(),
        })
    }

    fn content(&self, file_id: &str) -> Result<FileContent, SourceError> {
        Err(SourceError::UnknownFileId(file_id.to_string()))
    }
}

struct PageAssets;

impl Assets for PageAssets {
    fn get(&self, path: &str) -> Option<Asset> {
        match path {
            "index.html" => Some(Asset {
                bytes: Cow::Borrowed(b"<!doctype html><title>kemi</title>"),
                mime: "text/html; charset=utf-8",
            }),
            "live/page.js" => Some(Asset {
                bytes: Cow::Borrowed(b"/* page script */"),
                mime: "text/javascript; charset=utf-8",
            }),
            _ => None,
        }
    }
}

struct Quiet;

impl NoticeSink for Quiet {
    fn notify(&self, _notice: Notice) {}
}

/// 開発サーバの代わり。`/` は枠を拒むヘッダを付けた HTML、`/nonce` は nonce と
/// 'strict-dynamic' でスクリプトを縛る HTML、`/cookies` は受け取った Cookie ヘッダを返す。
async fn start_dev_server() -> (String, JoinHandle<()>) {
    async fn page() -> Response {
        (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::X_FRAME_OPTIONS, "DENY"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "frame-ancestors 'none'; script-src 'self'",
                ),
            ],
            "<!doctype html><html><head><title>dev</title></head><body>dev page</body></html>",
        )
            .into_response()
    }
    async fn cookies(headers: HeaderMap) -> Vec<u8> {
        headers
            .get(header::COOKIE)
            .map(|value| value.as_bytes().to_vec())
            .unwrap_or_else(|| b"(none)".to_vec())
    }
    async fn nonce_page() -> Response {
        (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "script-src 'nonce-dev' 'strict-dynamic'",
                ),
            ],
            "<!doctype html><html><head></head><body>nonce page</body></html>",
        )
            .into_response()
    }
    let app = Router::new()
        .route("/", get(page))
        .route("/nonce", get(nonce_page))
        .route("/cookies", get(cookies));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let authority = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (authority, task)
}

struct Running {
    review: String,
    live: String,
    live_port: u16,
    task: JoinHandle<Result<kemi_server::ServeOutcome, kemi_server::ServerError>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn start_review(authority: &str) -> Running {
    start_review_of(
        LiveTarget::Url {
            authority: authority.to_string(),
            start: "/".to_string(),
            display: format!("http://{authority}/"),
        },
        std::env::temp_dir(),
    )
    .await
}

async fn start_review_of(target: LiveTarget, root: std::path::PathBuf) -> Running {
    start_live(LiveLaunch::new(target, root)).await
}

async fn start_review_with_session(
    target: LiveTarget,
    root: std::path::PathBuf,
    session: Option<Arc<dyn SessionSink>>,
) -> Running {
    start_live(LiveLaunch {
        session,
        ..LiveLaunch::new(target, root)
    })
    .await
}

/// `--live` のレビューの起動の仕方。指定しないものは既定（ファイルの無いソースで、セッション・
/// エージェント・復元したスナップショットは無く、コードの表示は出さない）。
struct LiveLaunch {
    target: LiveTarget,
    root: std::path::PathBuf,
    source: Arc<dyn ReviewSource>,
    session: Option<Arc<dyn SessionSink>>,
    agent: Option<kemi_server::AgentParams>,
    code_view: bool,
    snapshots: Vec<PageSnapshot>,
    last_snapshot_number: u32,
    notices: Arc<dyn NoticeSink>,
    watcher: kemi_server::CreateWatcher,
}

impl LiveLaunch {
    fn new(target: LiveTarget, root: std::path::PathBuf) -> Self {
        LiveLaunch {
            target,
            root,
            source: Arc::new(EmptySource),
            session: None,
            agent: None,
            code_view: false,
            snapshots: Vec::new(),
            last_snapshot_number: 0,
            notices: Arc::new(Quiet),
            watcher: kemi_server::os_watcher(),
        }
    }
}

async fn start_live(launch: LiveLaunch) -> Running {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let review_port = listener.local_addr().unwrap().port();
    let live_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let live_port = live_listener.local_addr().unwrap().port();
    let params = ServeParams {
        source: launch.source,
        assets: Arc::new(PageAssets),
        token: "test-token".to_string(),
        results: None,
        session: launch.session,
        notices: launch.notices,
        share_address: None,
        public_host: None,
        agent: launch.agent,
        control: kemi_server::ServeControl::new(),
        live: Some(LiveParams {
            listener: live_listener,
            target: launch.target,
            root: launch.root,
            cookie: RELAY.to_string(),
            mock_secret: MOCK_SECRET.to_string(),
            code_view: launch.code_view,
            snapshots: launch.snapshots,
            last_snapshot_number: launch.last_snapshot_number,
        }),
        initial_explanation: None,
        clock: kemi_server::system_clock(),
        watcher: launch.watcher,
    };
    let task = tokio::spawn(serve(listener, params));
    Running {
        review: format!("http://127.0.0.1:{review_port}/s/test-token/"),
        live: format!("http://127.0.0.1:{live_port}"),
        live_port,
        task,
    }
}

fn relay_cookie(running: &Running) -> String {
    format!("kemi_live_{}={RELAY}", running.live_port)
}

#[tokio::test]
async fn opening_the_review_url_sets_an_http_only_strict_relay_cookie() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let response = http().get(&running.review).send().await.unwrap();

    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(cookie.starts_with(&relay_cookie(&running)), "{cookie}");
    assert!(cookie.contains("HttpOnly"), "{cookie}");
    assert!(cookie.contains("SameSite=Strict"), "{cookie}");
}

#[tokio::test]
async fn a_request_without_the_relay_cookie_is_refused() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;
    let client = http();

    let without = client.get(&running.live).send().await.unwrap();
    let wrong = client
        .get(&running.live)
        .header(
            header::COOKIE,
            format!("kemi_live_{}=guess", running.live_port),
        )
        .send()
        .await
        .unwrap();

    assert_eq!(without.status(), StatusCode::FORBIDDEN);
    assert_eq!(wrong.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_relay_cookie_is_removed_before_the_dev_server_sees_the_request() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let body = http()
        .get(format!("{}/cookies", running.live))
        .header(
            header::COOKIE,
            format!("theme=dark; {}", relay_cookie(&running)),
        )
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    assert_eq!(body, "theme=dark");
}

#[tokio::test]
async fn other_cookies_with_non_ascii_bytes_keep_the_relay_open_and_reach_the_dev_server_unchanged()
{
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;
    let mut cookie = "name=caf\u{e9}; ".as_bytes().to_vec();
    cookie.extend_from_slice(relay_cookie(&running).as_bytes());

    let response = http()
        .get(format!("{}/cookies", running.live))
        .header(
            header::COOKIE,
            reqwest::header::HeaderValue::from_bytes(&cookie).unwrap(),
        )
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.bytes().await.unwrap().as_ref(),
        "name=caf\u{e9}".as_bytes()
    );
}

#[tokio::test]
async fn a_page_that_refuses_frames_is_rewritten_and_gets_the_page_script() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let response = open_as_page(&running, "/").await;

    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get(header::X_FRAME_OPTIONS).is_none());
    let policy = response
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let review_origin = running.review.trim_end_matches("/s/test-token/");
    assert!(
        policy.contains(&format!("frame-ancestors {review_origin}")),
        "{policy}"
    );
    // 開発サーバの script-src 'self' に、差し込むスクリプトの 1 つだけが足される。
    let script_src: Vec<&str> = policy
        .split(';')
        .map(str::trim)
        .find_map(|directive| directive.strip_prefix("script-src "))
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(script_src.len(), 2, "{policy}");
    assert_eq!(script_src[0], "'self'", "{policy}");
    let body = response.text().await.unwrap();
    assert_eq!(body.matches("<script").count(), 1, "{body}");
    assert!(body.contains("dev page"), "{body}");
}

/// `headers` を付けて中継の `path` を取る。
async fn get_with(running: &Running, path: &str, headers: &[(&str, &str)]) -> String {
    let mut request = http()
        .get(format!("{}{path}", running.live))
        .header(header::COOKIE, relay_cookie(running));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.send().await.unwrap().text().await.unwrap()
}

/// `Sec-Fetch-Dest` を付けて中継の `path` を取る（ブラウザが要求の行き先に付ける見出し）。
async fn get_as(running: &Running, path: &str, dest: &str) -> String {
    get_with(running, path, &[("sec-fetch-dest", dest)]).await
}

#[tokio::test]
async fn html_fetched_by_the_page_scripts_is_relayed_without_the_page_script() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let fetched = get_as(&running, "/", "empty").await;
    let document = get_as(&running, "/", "document").await;
    let framed = get_as(&running, "/", "iframe").await;

    assert_eq!(
        fetched,
        "<!doctype html><html><head><title>dev</title></head><body>dev page</body></html>"
    );
    assert!(
        document.contains(r#"<script src="/__kemi/page.js""#),
        "{document}"
    );
    assert!(
        framed.contains(r#"<script src="/__kemi/page.js""#),
        "{framed}"
    );
}

/// ブラウザは `Sec-Fetch-Dest` を安全なオリジン（localhost など）にだけ送るので、`--bind` で
/// LAN のアドレスから平文の HTTP で開くと、移動にも fetch にも付かない。
#[tokio::test]
async fn without_sec_fetch_dest_only_a_navigation_gets_the_page_script() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let fetched = get_with(&running, "/", &[("accept", "*/*")]).await;
    let navigated = get_with(
        &running,
        "/",
        &[
            ("upgrade-insecure-requests", "1"),
            (
                "accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            ),
        ],
    )
    .await;

    assert_eq!(
        fetched,
        "<!doctype html><html><head><title>dev</title></head><body>dev page</body></html>"
    );
    assert!(
        navigated.contains(r#"<script src="/__kemi/page.js""#),
        "{navigated}"
    );
}

#[tokio::test]
async fn a_page_that_allows_scripts_by_nonce_lets_the_page_script_run_by_its_own_nonce() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let response = open_as_page(&running, "/nonce").await;

    let policy = response.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap()
        .to_string();
    let body = response.text().await.unwrap();
    let nonce = policy
        .split_whitespace()
        .filter_map(|source| source.strip_prefix("'nonce-")?.strip_suffix('\''))
        .find(|nonce| *nonce != "dev")
        .unwrap_or_else(|| panic!("no nonce for the page script: {policy}"));
    assert!(body.contains(&format!(r#"nonce="{nonce}""#)), "{body}");
}

#[tokio::test]
async fn the_page_script_is_served_on_the_relay_port_only_with_the_cookie() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;
    let client = http();

    let with = client
        .get(format!("{}/__kemi/page.js", running.live))
        .header(header::COOKIE, relay_cookie(&running))
        .send()
        .await
        .unwrap();
    let without = client
        .get(format!("{}/__kemi/page.js", running.live))
        .send()
        .await
        .unwrap();

    assert_eq!(with.status(), StatusCode::OK);
    assert_eq!(with.text().await.unwrap(), "/* page script */");
    assert_eq!(without.status(), StatusCode::FORBIDDEN);
}

// listen しないソケットへの接続拒否は Windows で未確認のため、Unix に限る。
#[cfg(unix)]
#[tokio::test]
async fn a_dev_server_that_refuses_connections_shows_a_waiting_page() {
    // 接続を拒否しつつ、並行する別のサーバにポートを取られないよう保持する。
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind((Ipv4Addr::LOCALHOST, 0).into()).unwrap();
    let authority = format!("127.0.0.1:{}", socket.local_addr().unwrap().port());
    let running = start_review(&authority).await;

    let response = http()
        .get(&running.live)
        .header(header::COOKIE, relay_cookie(&running))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let body = response.text().await.unwrap();
    assert!(body.contains(r#"<script src="/__kemi/page.js""#), "{body}");
    drop(socket);
}

#[tokio::test]
async fn a_dev_server_that_closes_without_responding_shows_a_waiting_page() {
    // 並行する別のサーバにポートを取られないよう、応答しない相手を最後まで保持する。
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let authority = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let running = start_review(&authority).await;

    let (_, response) = tokio::join!(
        async {
            let (stream, _) =
                tokio::time::timeout(std::time::Duration::from_secs(3), listener.accept())
                    .await
                    .expect("the relay did not connect to the dev server within 3 seconds")
                    .unwrap();
            drop(stream);
        },
        async {
            http()
                .get(&running.live)
                .header(header::COOKIE, relay_cookie(&running))
                .send()
                .await
                .unwrap()
        }
    );

    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let body = response.text().await.unwrap();
    assert!(body.contains(r#"<script src="/__kemi/page.js""#), "{body}");
}

#[tokio::test]
async fn the_review_tells_the_page_where_the_relay_listens() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let review: serde_json::Value = http()
        .get(format!("{}api/review", running.review))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(review["live"]["port"], running.live_port);
    assert_eq!(review["live"]["start"], "/");
    assert_eq!(review["live"]["page"], format!("http://{authority}/"));
    assert_eq!(review["live"]["code"], false);
}

// ---- 手元の HTML ファイル（R-PAGE-MODE の <ファイル>） ----

static SCRATCH_COUNTER: AtomicU64 = AtomicU64::new(0);

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        // 同名のケースを並行に実行しても、互いの作業ディレクトリを消さないため。
        let path = std::env::temp_dir().join(format!(
            "kemi-live-{name}-{}-{}",
            std::process::id(),
            SCRATCH_COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Scratch(std::fs::canonicalize(path).unwrap())
    }

    fn write(&self, relative: &str, content: &str) {
        let full = self.0.join(relative);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn start_file_review(root: &std::path::Path, path: &str) -> Running {
    start_review_of(
        LiveTarget::File {
            path: path.to_string(),
        },
        root.to_path_buf(),
    )
    .await
}

/// ブラウザが文書として開くときと同じく `Sec-Fetch-Dest: document` を付けて取る。
async fn open_as_page(running: &Running, path: &str) -> reqwest::Response {
    http()
        .get(format!("{}{path}", running.live))
        .header(header::COOKIE, relay_cookie(running))
        .header("sec-fetch-dest", "document")
        .send()
        .await
        .unwrap()
}

async fn get_with_cookie(running: &Running, path: &str) -> reqwest::Response {
    http()
        .get(format!("{}{path}", running.live))
        .header(header::COOKIE, relay_cookie(running))
        .send()
        .await
        .unwrap()
}

/// 待っているページはパスを `encodeURIComponent` して送る。ファイル名の空白などは、通常の配信と
/// 同じくパス自体の符号化も解いて探す。範囲の外を指すパスは、あっても無い扱いにする。
#[tokio::test]
async fn the_alive_check_finds_a_file_whose_name_is_percent_encoded_in_its_path() {
    let root = Scratch::new("alive-encoded");
    root.write("a b.html", "<p>spaced</p>");
    root.write("ページ.html", "<p>japanese</p>");
    let running = start_file_review(&root.0, "a b.html").await;
    // 根の親から根に戻るパス。在るファイルを指すが、`..` を含むので断る。
    let name = root.0.file_name().unwrap().to_str().unwrap();
    let outside = format!("%2F%252E%252E%2F{name}%2Fa%2520b.html");

    for (query, expected) in [
        ("%2Fa%2520b.html", StatusCode::NO_CONTENT),
        (
            "%2F%25E3%2583%259A%25E3%2583%25BC%25E3%2582%25B8.html",
            StatusCode::NO_CONTENT,
        ),
        ("%2Fmissing.html", StatusCode::BAD_GATEWAY),
        (outside.as_str(), StatusCode::BAD_GATEWAY),
    ] {
        let response = get_with_cookie(&running, &format!("/__kemi/alive?path={query}")).await;
        assert_eq!(response.status(), expected, "{query}");
    }
}

#[tokio::test]
async fn a_file_page_is_served_with_the_page_script_and_its_css() {
    let root = Scratch::new("served");
    root.write(
        "docs/page.html",
        "<html><head><link rel=stylesheet href=style.css></head><body>file page</body></html>",
    );
    root.write("docs/style.css", "p { color: red; }");
    let running = start_file_review(&root.0, "docs/page.html").await;

    let page = open_as_page(&running, "/docs/page.html").await;
    let css = get_with_cookie(&running, "/docs/style.css").await;

    assert_eq!(page.status(), StatusCode::OK);
    let body = page.text().await.unwrap();
    assert!(body.contains("file page"), "{body}");
    assert!(body.contains(r#"<script src="/__kemi/page.js""#), "{body}");
    assert_eq!(css.status(), StatusCode::OK);
    assert!(
        css.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/css")
    );
    assert_eq!(css.text().await.unwrap(), "p { color: red; }");
}

#[tokio::test]
async fn an_html_file_fetched_by_the_page_scripts_is_served_without_the_page_script() {
    let root = Scratch::new("fetched");
    root.write("page.html", "<html><body>page</body></html>");
    root.write("part.html", "<p>part</p>");
    let running = start_file_review(&root.0, "page.html").await;

    let fetched = get_as(&running, "/part.html", "empty").await;
    let framed = get_as(&running, "/page.html", "iframe").await;

    assert_eq!(fetched, "<p>part</p>");
    assert!(
        framed.contains(r#"<script src="/__kemi/page.js""#),
        "{framed}"
    );
}

#[tokio::test]
async fn a_file_page_whose_name_needs_percent_encoding_opens_at_its_start_url() {
    let root = Scratch::new("encoded-page");
    root.write("50% #1 ページ.html", "<p>encoded page</p>");
    let running = start_file_review(&root.0, "50% #1 ページ.html").await;
    let review = get_review_json(&running, "api/review").await;

    let page = get_with_cookie(&running, review["live"]["start"].as_str().unwrap()).await;

    assert_eq!(page.status(), StatusCode::OK);
    assert!(page.text().await.unwrap().contains("encoded page"));
}

#[tokio::test]
async fn a_file_page_in_another_encoding_is_served_with_its_own_bytes_and_declaration() {
    let root = Scratch::new("shift-jis");
    // Shift_JIS の「日本」。UTF-8 としては読めない。
    let mut html = br#"<html><head><meta charset="shift_jis"></head><body>"#.to_vec();
    html.extend_from_slice(&[0x93, 0xfa, 0x96, 0x7b]);
    html.extend_from_slice(b"</body></html>");
    std::fs::write(root.0.join("page.html"), &html).unwrap();
    let running = start_file_review(&root.0, "page.html").await;

    let page = get_with_cookie(&running, "/page.html").await;

    let content_type = page.headers()[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .to_ascii_lowercase();
    assert!(!content_type.contains("utf-8"), "{content_type}");
    let body = page.bytes().await.unwrap();
    assert!(
        body.windows(4)
            .any(|window| window == [0x93, 0xfa, 0x96, 0x7b]),
        "{body:?}"
    );
}

#[tokio::test]
async fn an_html_file_over_32_mb_opened_as_a_page_is_not_served_but_can_still_be_fetched() {
    let root = Scratch::new("large");
    let mut html = b"<html><body><p>large page</p>".to_vec();
    html.resize(32 * 1024 * 1024 + 1, b' ');
    std::fs::write(root.0.join("page.html"), &html).unwrap();
    let running = start_file_review(&root.0, "page.html").await;

    let page = open_as_page(&running, "/page.html").await;
    let fetched = get_as(&running, "/page.html", "empty").await;

    let body = page.text().await.unwrap();
    assert!(
        !body.contains("large page"),
        "{}",
        &body[..body.len().min(200)]
    );
    assert_eq!(fetched.len(), html.len());
}

#[tokio::test]
async fn a_file_review_needs_the_relay_cookie_too() {
    let root = Scratch::new("cookie");
    root.write("page.html", "<p>file page</p>");
    let running = start_file_review(&root.0, "page.html").await;

    let response = http()
        .get(format!("{}/page.html", running.live))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn paths_outside_the_range_and_inside_dot_git_are_not_served() {
    let root = Scratch::new("range");
    root.write("site/page.html", "<p>inside</p>");
    root.write("site/.git/config", "[core]");
    root.write("secret.html", "<p>secret</p>");
    let running = start_file_review(&root.0.join("site"), "page.html").await;

    for path in [
        "/%2e%2e/secret.html",
        "/..%2fsecret.html",
        "/.git/config",
        "/missing.css",
    ] {
        let response = get_with_cookie(&running, path).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        let body = response.text().await.unwrap();
        assert!(
            !body.contains("<p>secret</p>") && !body.contains("[core]"),
            "{path}: {body}"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlink_whose_target_is_outside_the_range_is_not_served() {
    let root = Scratch::new("link");
    root.write("site/page.html", "<p>inside</p>");
    root.write("secret.html", "<p>secret</p>");
    std::os::unix::fs::symlink(root.0.join("secret.html"), root.0.join("site/link.html")).unwrap();
    let running = start_file_review(&root.0.join("site"), "page.html").await;

    let response = get_with_cookie(&running, "/link.html").await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_missing_file_page_is_answered_as_not_found() {
    let root = Scratch::new("missing");
    let running = start_file_review(&root.0, "gone.html").await;

    let response = get_with_cookie(&running, "/gone.html").await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

// ---- スナップショット（R-PAGE-SNAPSHOT） ----

async fn post_review(running: &Running, path: &str, body: serde_json::Value) -> reqwest::Response {
    let origin = running
        .review
        .trim_end_matches("/s/test-token/")
        .to_string();
    http()
        .post(format!("{}{path}", running.review))
        .header(header::ORIGIN, origin)
        .json(&body)
        .send()
        .await
        .unwrap()
}

async fn get_review_json(running: &Running, path: &str) -> serde_json::Value {
    http()
        .get(format!("{}{path}", running.review))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test]
async fn a_snapshot_is_kept_listed_and_returned() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let taken = post_review(
        &running,
        "api/snapshot",
        serde_json::json!({ "page": "/", "width": 1280, "kind": "start", "html": "<p>then</p>" }),
    )
    .await;
    assert_eq!(taken.status(), StatusCode::OK);
    let taken: serde_json::Value = taken.json().await.unwrap();
    let list = get_review_json(&running, "api/snapshots").await;
    let one = get_review_json(
        &running,
        &format!("api/snapshot/{}", taken["id"].as_str().unwrap()),
    )
    .await;

    assert_eq!(taken["page"], "/");
    assert_eq!(taken["width"], 1280);
    assert_eq!(taken["kind"], "start");
    assert_eq!(list["snapshots"].as_array().unwrap().len(), 1);
    assert_eq!(list["snapshots"][0]["id"], taken["id"]);
    assert!(
        list["snapshots"][0].get("html").is_none(),
        "the list carries no bodies"
    );
    assert_eq!(one["html"], "<p>then</p>");
}

#[tokio::test]
async fn a_snapshot_over_two_megabytes_is_refused_and_not_kept() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let refused = post_review(
        &running,
        "api/snapshot",
        serde_json::json!({ "page": "/", "width": 1280, "kind": "manual", "html": "x".repeat(2 * 1024 * 1024 + 1) }),
    )
    .await;
    let list = get_review_json(&running, "api/snapshots").await;

    assert_eq!(refused.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(list["snapshots"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn a_snapshot_keeps_the_element_description_and_returns_it_with_the_body() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;
    let description = serde_json::json!({
        "width": 1280,
        "height": 800,
        "styles": [{ "color": "rgb(0, 0, 0)" }],
        "elements": [{ "parent": -1, "tag": "html", "id": "", "cls": "", "text": "", "box": [0, 0, 1280, 800], "style": 0 }],
    });

    let taken = post_review(
        &running,
        "api/snapshot",
        serde_json::json!({ "page": "/", "width": 1280, "kind": "manual", "html": "<p>then</p>", "description": description }),
    )
    .await;
    assert_eq!(taken.status(), StatusCode::OK);
    let taken: serde_json::Value = taken.json().await.unwrap();
    let one = get_review_json(
        &running,
        &format!("api/snapshot/{}", taken["id"].as_str().unwrap()),
    )
    .await;

    assert_eq!(one["description"], description);
}

#[tokio::test]
async fn the_two_megabyte_limit_counts_the_html_and_not_the_description() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;
    let element = serde_json::json!({ "parent": 0, "tag": "div", "id": "", "cls": "", "text": "x".repeat(100), "box": [0, 0, 10, 10], "style": 0 });
    let description = serde_json::json!({
        "width": 1280,
        "height": 800,
        "styles": [{}],
        "elements": vec![element; 10_000],
    });

    let taken = post_review(
        &running,
        "api/snapshot",
        serde_json::json!({ "page": "/", "width": 1280, "kind": "manual", "html": "x".repeat(2 * 1024 * 1024 - 1024), "description": description }),
    )
    .await;

    assert_eq!(taken.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_snapshot_of_an_unknown_kind_is_refused() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let refused = post_review(
        &running,
        "api/snapshot",
        serde_json::json!({ "page": "/", "width": 1280, "kind": "later", "html": "<p></p>" }),
    )
    .await;

    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// ---- モック（live-compare.md の R-PAGE-MOCK） ----

#[tokio::test]
async fn a_mock_inside_the_range_is_assigned_to_a_page_and_listed() {
    let root = Scratch::new("mock-assign");
    root.write("page.html", "<p>page</p>");
    root.write("mocks/next.html", "<p>mock</p>");
    let running = start_file_review(&root.0, "page.html").await;

    let assigned = post_review(
        &running,
        "api/mock",
        serde_json::json!({ "page": "/page.html", "path": "mocks/next.html" }),
    )
    .await;
    assert_eq!(assigned.status(), StatusCode::OK);
    let assigned: serde_json::Value = assigned.json().await.unwrap();
    let list = get_review_json(&running, "api/mocks").await;

    assert_eq!(assigned["page"], "/page.html");
    assert_eq!(assigned["path"], "mocks/next.html");
    assert_eq!(list["mocks"][0]["page"], "/page.html");
}

#[tokio::test]
async fn a_mock_outside_the_range_or_not_html_is_refused_with_the_reason() {
    let root = Scratch::new("mock-refuse");
    root.write("site/page.html", "<p>page</p>");
    root.write("site/notes.txt", "notes");
    root.write("secret.html", "<p>secret</p>");
    let running = start_file_review(&root.0.join("site"), "page.html").await;

    for path in ["../secret.html", "notes.txt", "missing.html"] {
        let refused = post_review(
            &running,
            "api/mock",
            serde_json::json!({ "page": "/page.html", "path": path }),
        )
        .await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        let body: serde_json::Value = refused.json().await.unwrap();
        assert!(
            !body["error"].as_str().unwrap().trim().is_empty(),
            "{path}: {body}"
        );
    }
    let list = get_review_json(&running, "api/mocks").await;
    assert_eq!(list["mocks"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn a_mock_outside_the_range_gets_the_same_answer_whether_or_not_it_exists() {
    let root = Scratch::new("mock-outside-oracle");
    root.write("site/page.html", "<p>page</p>");
    let running = start_file_review(&root.0.join("site"), "page.html").await;
    let assign = |path: String| {
        let running = &running;
        async move {
            let answer = post_review(
                running,
                "api/mock",
                serde_json::json!({ "page": "/page.html", "path": path }),
            )
            .await;
            (answer.status(), answer.text().await.unwrap())
        }
    };

    for probe in ["probe.html", "dir/probe.html"] {
        let path = root.0.join(probe).to_string_lossy().into_owned();
        let missing = assign(path.clone()).await;
        root.write(probe, "<p>outside</p>");
        let existing = assign(path).await;

        assert_eq!(missing, existing, "{probe}");
        assert_eq!(missing.0, StatusCode::UNPROCESSABLE_ENTITY, "{probe}");
    }
}

#[tokio::test]
async fn a_mock_given_as_an_absolute_path_inside_the_range_is_assigned() {
    let root = Scratch::new("mock-absolute");
    root.write("page.html", "<p>page</p>");
    root.write("mocks/next.html", "<p>mock</p>");
    let running = start_file_review(&root.0, "page.html").await;
    let absolute = std::fs::canonicalize(root.0.join("mocks/next.html")).unwrap();

    let assigned = post_review(
        &running,
        "api/mock",
        serde_json::json!({ "page": "/page.html", "path": absolute.to_string_lossy() }),
    )
    .await;

    assert_eq!(assigned.status(), StatusCode::OK);
    let assigned: serde_json::Value = assigned.json().await.unwrap();
    assert_eq!(assigned["path"], "mocks/next.html");
}

#[tokio::test]
async fn a_removed_mock_is_no_longer_listed() {
    let root = Scratch::new("mock-remove");
    root.write("page.html", "<p>page</p>");
    root.write("mock.html", "<p>mock</p>");
    let running = start_file_review(&root.0, "page.html").await;
    post_review(
        &running,
        "api/mock",
        serde_json::json!({ "page": "/page.html", "path": "mock.html" }),
    )
    .await;

    let removed = post_review(
        &running,
        "api/mock",
        serde_json::json!({ "page": "/page.html", "path": null }),
    )
    .await;

    assert_eq!(removed.status(), StatusCode::OK);
    let list = get_review_json(&running, "api/mocks").await;
    assert_eq!(list["mocks"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn a_mock_whose_name_needs_percent_encoding_is_served_at_its_url() {
    let root = Scratch::new("encoded-mock");
    root.write("page.html", "<p>page</p>");
    root.write("mocks/50% #1.html", "<p>encoded mock</p>");
    root.write("mocks/50%25.html", "<p>other mock</p>");
    let running = start_file_review(&root.0, "page.html").await;
    let base = running
        .review
        .trim_end_matches("/s/test-token/")
        .to_string();

    for (path, content) in [
        ("mocks/50% #1.html", "encoded mock"),
        ("mocks/50%25.html", "other mock"),
    ] {
        let assigned: serde_json::Value = post_review(
            &running,
            "api/mock",
            serde_json::json!({ "page": "/page.html", "path": path }),
        )
        .await
        .json()
        .await
        .unwrap();
        let mock = http()
            .get(format!("{base}{}", assigned["url"].as_str().unwrap()))
            .send()
            .await
            .unwrap();

        assert_eq!(mock.status(), StatusCode::OK, "{path}");
        assert!(mock.text().await.unwrap().contains(content), "{path}");
    }
}

#[tokio::test]
async fn the_mock_file_list_shows_200_files_with_the_total_and_a_search_finds_the_others() {
    let root = Scratch::new("mock-files-limit");
    root.write("page.html", "<p>page</p>");
    for index in 0..200 {
        root.write(&format!("mocks/m{index:03}.html"), "<p>mock</p>");
    }
    root.write("mocks/notes.txt", "not html");
    let running = start_file_review(&root.0, "page.html").await;

    let all = get_review_json(&running, "api/mock-files?q=").await;
    let found = get_review_json(&running, "api/mock-files?q=PAGE").await;

    let files = all["files"].as_array().unwrap();
    assert_eq!(files.len(), 200);
    assert_eq!(all["total"], 201);
    assert_eq!(files[0], "mocks/m000.html");
    assert!(!files.contains(&serde_json::json!("page.html")));
    assert_eq!(found["files"], serde_json::json!(["page.html"]));
    assert_eq!(found["total"], 1);
}

#[tokio::test]
async fn the_mock_file_list_needs_the_page_token() {
    let root = Scratch::new("mock-files-token");
    root.write("page.html", "<p>page</p>");
    let running = start_file_review(&root.0, "page.html").await;
    let without = running.review.replace("/s/test-token/", "/s/wrong-token/");

    let refused = http()
        .get(format!("{without}api/mock-files?q="))
        .send()
        .await
        .unwrap();

    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mock_files_are_served_without_the_token_or_the_cookie_inside_the_range_only() {
    let root = Scratch::new("mock-serve");
    root.write("site/page.html", "<p>page</p>");
    root.write(
        "site/mock.html",
        "<link rel=stylesheet href=mock.css><p>mock</p>",
    );
    root.write("site/mock.css", "p { color: green; }");
    root.write("site/.git/config", "[core]");
    root.write("secret.html", "<p>secret</p>");
    let running = start_file_review(&root.0.join("site"), "page.html").await;
    let base = running
        .review
        .trim_end_matches("/s/test-token/")
        .to_string();

    let page = http()
        .get(format!("{base}/m/{MOCK_SECRET}/mock.html"))
        .send()
        .await
        .unwrap();
    let css = http()
        .get(format!("{base}/m/{MOCK_SECRET}/mock.css"))
        .send()
        .await
        .unwrap();

    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(
        page.headers()[header::CONTENT_SECURITY_POLICY],
        "sandbox allow-scripts"
    );
    assert!(page.text().await.unwrap().contains("<p>mock</p>"));
    assert_eq!(css.status(), StatusCode::OK);
    for path in [
        format!("/m/{MOCK_SECRET}/..%2fsecret.html"),
        format!("/m/{MOCK_SECRET}/.git/config"),
        "/m/wrong-secret/mock.html".to_string(),
    ] {
        let refused = http().get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

// ---- ページへのコメント（live.md の R-PAGE-COMMENT、output.md の R-SUBMIT の `page`） ----

fn page_place(n: u32, kind: &str) -> serde_json::Value {
    serde_json::json!({
        "n": n,
        "kind": kind,
        "points": if kind == "element" { serde_json::json!([]) } else { serde_json::json!([{ "x": 10, "y": 20.5 }, { "x": 30, "y": 40 }]) },
        "elements": [{ "selector": "#buy", "text": "Buy", "rect": { "x": 0, "y": 120, "w": 200, "h": 60 } }],
    })
}

async fn add_page_comment(running: &Running, places: serde_json::Value) -> reqwest::Response {
    post_review(
        running,
        "api/comment",
        serde_json::json!({
            "op": "add_page",
            "page": { "url": "/products?x=1", "width": 390, "places": places },
            "body": "1 is too large",
        }),
    )
    .await
}

#[tokio::test]
async fn a_page_comment_is_added_in_the_page_group_with_its_places_in_number_order() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let added = add_page_comment(
        &running,
        serde_json::json!([page_place(2, "pen"), page_place(1, "element")]),
    )
    .await;

    assert_eq!(added.status(), StatusCode::OK);
    let comment: serde_json::Value = added.json().await.unwrap();
    assert_eq!(comment["group_id"], "page");
    assert_eq!(comment["group_title"], "Page");
    for key in ["path", "side", "start_line", "end_line", "suggestion"] {
        assert!(comment[key].is_null(), "{key}: {comment}");
    }
    assert_eq!(comment["quote"], serde_json::json!([]));
    assert_eq!(comment["outdated"], false);
    assert_eq!(comment["page"]["url"], "/products?x=1");
    assert_eq!(comment["page"]["width"], 390);
    assert_eq!(comment["page"]["places"][0]["n"], 1);
    assert_eq!(comment["page"]["places"][0]["kind"], "element");
    assert_eq!(
        comment["page"]["places"][0]["points"],
        serde_json::json!([])
    );
    assert_eq!(
        comment["page"]["places"][0]["elements"][0],
        serde_json::json!({ "selector": "#buy", "text": "Buy", "rect": { "x": 0.0, "y": 120.0, "w": 200.0, "h": 60.0 } })
    );
    assert_eq!(comment["page"]["places"][1]["n"], 2);
    assert_eq!(comment["page"]["places"][1]["kind"], "pen");
    // 小数部の無い座標は整数として書き、小数の座標はそのままの値で書く（R-PAGE-COMMENT）。
    assert_eq!(
        comment["page"]["places"][1]["points"],
        serde_json::json!([{ "x": 10, "y": 20.5 }, { "x": 30, "y": 40 }])
    );
    assert!(comment["page"]["image"].is_null());
    let review = get_review_json(&running, "api/review").await;
    assert_eq!(review["comments"][0]["page"], comment["page"]);
}

#[tokio::test]
async fn a_page_comment_whose_place_numbers_skip_one_is_refused() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    let refused = add_page_comment(
        &running,
        serde_json::json!([page_place(1, "element"), page_place(3, "pen")]),
    )
    .await;

    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let review = get_review_json(&running, "api/review").await;
    assert_eq!(review["comments"], serde_json::json!([]));
}

#[tokio::test]
async fn a_page_comment_without_a_place_with_a_repeated_number_or_an_unknown_kind_is_refused() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;

    for places in [
        serde_json::json!([]),
        serde_json::json!([page_place(1, "element"), page_place(1, "arrow")]),
        serde_json::json!([page_place(1, "circle")]),
    ] {
        let refused = add_page_comment(&running, places.clone()).await;
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{places}");
        let message = refused.text().await.unwrap();
        assert!(message.is_ascii(), "{message}");
    }
    let review = get_review_json(&running, "api/review").await;
    assert_eq!(review["comments"], serde_json::json!([]));
}

#[tokio::test]
async fn editing_a_page_comment_changes_only_its_body() {
    let (authority, _dev) = start_dev_server().await;
    let running = start_review(&authority).await;
    let added: serde_json::Value =
        add_page_comment(&running, serde_json::json!([page_place(1, "arrow")]))
            .await
            .json()
            .await
            .unwrap();

    let edited = post_review(
        &running,
        "api/comment",
        serde_json::json!({
            "op": "edit", "id": added["id"], "body": "make it smaller",
            "page": { "url": "/other", "width": 1280, "places": [page_place(2, "pen")] },
        }),
    )
    .await;

    assert_eq!(edited.status(), StatusCode::OK);
    let edited: serde_json::Value = edited.json().await.unwrap();
    assert_eq!(edited["body"], "make it smaller");
    assert_eq!(edited["page"], added["page"]);
}

async fn page_body_boundary(op: &str) {
    let (authority, dev) = start_dev_server().await;
    let scratch = Scratch::new(&format!("page-body-boundary-{op}"));
    let store = kemi_core::session::SessionStore::new(scratch.0.clone());
    let info = stored_session_info(&authority, &scratch);
    let id = info.id.clone();
    let sink = Arc::new(StoredSession::start(&store, info).unwrap());
    let saved_state = || store.read(&id).unwrap().state;
    let running = start_review_with_session(
        LiveTarget::Url {
            authority: authority.clone(),
            start: "/".into(),
            display: format!("http://{authority}/"),
        },
        scratch.0.clone(),
        Some(sink.clone()),
    )
    .await;
    let added: serde_json::Value =
        add_page_comment(&running, serde_json::json!([page_place(1, "element")]))
            .await
            .json()
            .await
            .unwrap();
    let boundary = "あ".repeat(21_845) + "x";
    {
        let request = |body: &str| serde_json::json!({"op":op,"id":added["id"],"page":{"url":"/products?x=1","width":390,"places":[page_place(1,"element")]},"body":body});
        let accepted = post_review(&running, "api/comment", request(&boundary)).await;
        assert_eq!(accepted.status(), 200, "{op}");
        let before = get_review_json(&running, "api/review").await;
        let saved = saved_state();
        let refused =
            post_review(&running, "api/comment", request(&(boundary.clone() + "x"))).await;
        assert_eq!(refused.status(), 413, "{op}");
        assert!(refused.text().await.unwrap().contains("body"));
        let after = get_review_json(&running, "api/review").await;
        assert_eq!(before["comments"], after["comments"]);
        assert_eq!(before["agent"], after["agent"]);
        assert_eq!(saved_state(), saved);
        assert_eq!(
            post_review(&running, "api/comment", request("next"))
                .await
                .status(),
            200
        );
        let next = saved_state();
        assert_eq!(next.last_seq, saved.last_seq + u32::from(op != "edit"));
        assert_eq!(
            next.last_comment,
            saved.last_comment + u32::from(op == "add_page")
        );
        assert_eq!(next.last_reply, saved.last_reply + u32::from(op == "reply"));
    }
    dev.abort();
}

#[tokio::test]
async fn page_comment_additions_accept_the_utf8_boundary_and_reject_overflow_without_changes() {
    page_body_boundary("add_page").await;
}
#[tokio::test]
async fn page_comment_edits_accept_the_utf8_boundary_and_reject_overflow_without_changes() {
    page_body_boundary("edit").await;
}
#[tokio::test]
async fn page_comment_replies_accept_the_utf8_boundary_and_reject_overflow_without_changes() {
    page_body_boundary("reply").await;
}

/// 割り込む要求。画像を書いた直後に別のスレッドで送り、応答の状態を返す。
type Interruption = Box<dyn FnOnce() -> std::sync::mpsc::Receiver<StatusCode> + Send>;

/// 本物のセッションに書く sink。画像を書いた直後に、割り込む要求を送って少し待つ。
/// 画像の保存のほかは本物にそのまま渡す。
struct InterruptedImageSink {
    stored: StoredSession,
    interruption: std::sync::Mutex<Option<Interruption>>,
    answer: std::sync::Mutex<Option<std::sync::mpsc::Receiver<StatusCode>>>,
    runtime: tokio::runtime::Handle,
}

impl SessionSink for InterruptedImageSink {
    fn save_explanation_state(&self, state: SessionState) -> Result<(), SessionError> {
        self.stored.save_explanation_state(state)
    }
    fn initial_title(&self) -> Option<String> {
        self.stored.initial_title()
    }
    fn save_frozen_copy(
        &self,
        copy: kemi_core::session::PreparedCopy,
        state: SessionState,
    ) -> Result<bool, SessionError> {
        self.stored.save_frozen_copy(copy, state)
    }
    fn review_id(&self) -> Option<String> {
        self.stored.review_id()
    }
    fn is_resumed(&self) -> bool {
        self.stored.is_resumed()
    }
    fn save_issued_state(&self, state: SessionState) -> Result<(), SessionError> {
        self.stored.save_issued_state(state)
    }
    fn initial_state(&self) -> SessionState {
        self.stored.initial_state()
    }
    fn needs_copy(&self) -> bool {
        self.stored.needs_copy()
    }
    fn describe_review(&self, title: &str, total_files: usize) {
        self.stored.describe_review(title, total_files);
    }
    fn save_state(&self, state: SessionState) -> Result<(), SessionError> {
        self.stored.save_state(state)
    }
    fn mark_unresumable(&self, reason: &str) -> Result<(), SessionError> {
        self.stored.mark_unresumable(reason)
    }
    fn delete(&self) -> Result<(), SessionError> {
        self.stored.delete()
    }
    fn save_snapshot(
        &self,
        snapshot: &PageSnapshot,
        comments: &std::collections::BTreeSet<String>,
    ) -> FilesWrite {
        self.stored.save_snapshot(snapshot, comments)
    }

    fn save_image(
        &self,
        comment_id: &str,
        bytes: &[u8],
        comments: &std::collections::BTreeSet<String>,
    ) -> FilesWrite {
        let written = self.stored.save_image(comment_id, bytes, comments);
        let interruption = self.interruption.lock().unwrap().take();
        if let Some(interrupt) = interruption {
            let answer = interrupt();
            // この作業スレッドが止まっている間も、ほかの作業スレッドに入出力を見させる。
            // 何かを起こさないと、寝ている作業スレッドは割り込んだ要求に気づかない。この
            // スレッドから spawn すると止まっているこのスレッドに積まれるので、外から積む。
            let runtime = self.runtime.clone();
            std::thread::spawn(move || drop(runtime.spawn(async {})))
                .join()
                .unwrap();
            // 保存が画像の書き込みを待つなら、割り込んだ要求はこの間には終わらない。
            // 300 ms は割り込んだ要求が画像の書き込みの間に走るための時間の代わり。負荷で間に
            // 合わないと、書き込みの後に走って競合が起きないまま通る（見逃し）ことはあるが、偽に
            // 落ちることは無い。要求が門を待っていることは外から観測できず、決定的にするには
            // 製品に観測点が要る。
            let answer = match answer.recv_timeout(std::time::Duration::from_millis(300)) {
                Ok(status) => {
                    let (send, again) = std::sync::mpsc::channel();
                    send.send(status).unwrap();
                    again
                }
                Err(_) => answer,
            };
            *self.answer.lock().unwrap() = Some(answer);
        }
        written
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_snapshot_taken_while_a_comment_image_is_written_does_not_take_it_for_a_deleted_comments_image()
 {
    use kemi_core::session::{SessionInfo, SessionMode, SessionStore};

    let (authority, _dev) = start_dev_server().await;
    let sessions = Scratch::new("interrupted-image-sessions");
    let root = Scratch::new("interrupted-image");
    // 画像とスナップショットが並んでは入らない上限。画像を削除したコメントのものと
    // 見誤れば、スナップショットのために画像が消える。
    let store = SessionStore::new(sessions.0.clone()).with_files_limit(2000);
    let stored = StoredSession::start(
        &store,
        SessionInfo {
            id: "01HF7YAT00PAGE000000000000".to_string(),
            created: 1,
            updated: 1,
            workspace: root.0.clone(),
            workspace_key: "00000000000000aa".to_string(),
            mode: SessionMode::Live {
                page: kemi_core::domain::live::LivePage::Url(format!("http://{authority}/")),
                root: root.0.clone(),
            },
            title: "live".to_string(),
            total_files: 0,
        },
    )
    .unwrap();
    let sink = Arc::new(InterruptedImageSink {
        stored,
        interruption: std::sync::Mutex::new(None),
        answer: std::sync::Mutex::new(None),
        runtime: tokio::runtime::Handle::current(),
    });
    let running = start_review_with_session(
        LiveTarget::Url {
            authority: authority.clone(),
            start: "/".to_string(),
            display: format!("http://{authority}/"),
        },
        root.0.clone(),
        Some(sink.clone()),
    )
    .await;
    // 画像を書いた後、コメントが状態に入る前に、スナップショットを取る。
    let review = running.review.clone();
    let origin = review.trim_end_matches("/s/test-token/").to_string();
    *sink.interruption.lock().unwrap() = Some(Box::new(move || {
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let status = runtime.block_on(async {
                http()
                    .post(format!("{review}api/snapshot"))
                    .header(header::ORIGIN, origin)
                    .json(&serde_json::json!({
                        "page": "/", "width": 390, "kind": "manual",
                        "html": incompressible_text(1200, 1),
                    }))
                    .send()
                    .await
                    .unwrap()
                    .status()
            });
            send.send(status).unwrap();
        });
        answer
    }));

    let added = add_page_comment_with_image(&running, incompressible_image(1200)).await;

    let answer = sink.answer.lock().unwrap().take().unwrap();
    // スナップショットの要求と画像の書き込みが互いを待って止まる退行でも、テストを止めない。
    let status = answer
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the snapshot request answered");
    assert_eq!(status, StatusCode::OK);
    assert!(added.get("image_unsaved").is_none(), "{added}");
    let saved = &store
        .read("01HF7YAT00PAGE000000000000")
        .unwrap()
        .state
        .comments;
    let kemi_core::domain::review::CommentTarget::Page(page) = &saved[0].target else {
        panic!("{saved:?}");
    };
    let image = page.image.as_deref().unwrap();
    assert!(std::path::Path::new(image).exists(), "{image}");
}

// ---- スナップショットとコメントの画像の保存（R-PAGE-SESSION の 20 MB の規則） ----

struct ToggleScan {
    fail: std::sync::atomic::AtomicBool,
}
impl ReviewSource for ToggleScan {
    fn content_side(
        &self,
        file_id: &str,
        side: kemi_core::domain::review::Side,
    ) -> Result<Option<Vec<u8>>, SourceError> {
        Ok(self.content(file_id)?.into_side(side))
    }

    fn review(&self) -> Result<ReviewMeta, SourceError> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            Err(SourceError::Git("scan failed".into()))
        } else {
            EmptySource.review()
        }
    }
    fn content(&self, id: &str) -> Result<FileContent, SourceError> {
        Err(SourceError::UnknownFileId(id.into()))
    }
}

#[tokio::test]
async fn live_resume_failed_scan_has_no_code_token_until_a_successful_new_generation() {
    resumed_code_failure_case(false).await;
}

#[tokio::test]
async fn a_known_base_explanation_can_be_updated_while_resumed_code_is_unavailable() {
    resumed_code_failure_case(true).await;
}

async fn resumed_code_failure_case(update_explanation: bool) {
    let (authority, dev) = start_dev_server().await;
    let scratch = Scratch::new("failed-scan");
    let store = kemi_core::session::SessionStore::new(scratch.0.clone());
    let info = stored_session_info(&authority, &scratch);
    let id = info.id.clone();
    let mut open = store.create(info).unwrap();
    let state = kemi_core::session::SessionState {
        display:Some(kemi_core::domain::display_version::DisplayVersions::initial(&id).unwrap()),
        explanation:Some(serde_json::from_value(serde_json::json!({"current_revision":1,"versions":[{"revision":1,"base_display_version":format!("{id}:1"),"sections":[{"id":"s","title":"Section","blocks":[{"id":"b","part":{"type":"text","body":"before"},"references":[]}]}]}]})).unwrap()),
        ..kemi_core::session::SessionState::default()
    };
    open.save_issued_state(state).unwrap();
    drop(open);
    let sink = Arc::new(StoredSession::resume(&store, &id).unwrap());
    let source = Arc::new(ToggleScan {
        fail: std::sync::atomic::AtomicBool::new(true),
    });
    let agent_listener = kemi_server::bind_agent_listener().await.unwrap();
    let agent_port = agent_listener.local_addr().unwrap().port();
    let running = start_live(LiveLaunch {
        source: source.clone(),
        session: Some(sink.clone()),
        agent: update_explanation.then_some(kemi_server::AgentParams {
            listener: agent_listener,
            token: "agent-token".into(),
            review: id.clone(),
        }),
        code_view: true,
        ..LiveLaunch::new(
            LiveTarget::Url {
                authority: authority.clone(),
                start: "/".into(),
                display: format!("http://{authority}/"),
            },
            scratch.0.clone(),
        )
    })
    .await;
    let url = running.review.clone();
    let response = http().get(format!("{url}api/review")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    let body: serde_json::Value = response.json().await.unwrap();
    assert!(body["diff_display_version"].is_null());
    assert_eq!(body["live"]["code"], false);
    assert!(body["code_unavailable"].as_str().is_some());
    assert_eq!(body["explanation"]["current_revision"], 1);
    if update_explanation {
        let response=http().post(format!("http://127.0.0.1:{agent_port}/a/agent-token/explain")).json(&serde_json::json!({"expected_revision":1,"base_display_version":format!("{id}:1"),"sections":[{"id":"s","title":"Section","blocks":[{"id":"b","part":{"type":"text","body":"updated"},"references":[{"type":"code","unit":null,"group_id":"old","path":"old.txt","side":"new","start_line":1,"end_line":2}]}]}]})).send().await.unwrap();
        assert_eq!(response.status(), 200);
    }
    assert_eq!(store.read(&id).unwrap().state.display.unwrap().issued, 1);
    source
        .fail
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let restored: serde_json::Value = http()
        .get(format!("{url}api/review?refresh=1"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(restored["diff_display_version"], format!("{id}:2"));
    assert_eq!(restored["live"]["code"], true);
    assert_eq!(
        restored["explanation"]["current_revision"],
        if update_explanation { 2 } else { 1 }
    );
    drop(running);
    dev.abort();
}

/// `start_stored_review` が開くセッションの情報。
fn stored_session_info(authority: &str, sessions: &Scratch) -> kemi_core::session::SessionInfo {
    use kemi_core::session::{SessionInfo, SessionMode};
    SessionInfo {
        id: "01HF7YAT00PAGE000000000000".to_string(),
        created: 1,
        updated: 1,
        workspace: sessions.0.clone(),
        workspace_key: "00000000000000aa".to_string(),
        mode: SessionMode::Live {
            page: kemi_core::domain::live::LivePage::Url(format!("http://{authority}/")),
            root: sessions.0.clone(),
        },
        title: "live".to_string(),
        total_files: 0,
    }
}

/// `<id>.files/` の上限を `files_limit` にしたセッションで、`--live` のレビューを始める。
/// 復元と同じく、`<id>.files/` に残るスナップショットの番号の続きから振る。
async fn start_stored_review(
    authority: &str,
    sessions: &Scratch,
    files_limit: u64,
    snapshots: Vec<PageSnapshot>,
) -> Running {
    let stored = StoredSession::start(
        &kemi_core::session::SessionStore::new(sessions.0.clone()).with_files_limit(files_limit),
        stored_session_info(authority, sessions),
    )
    .unwrap();
    let last_snapshot_number = stored.last_snapshot_number();
    start_live(LiveLaunch {
        session: Some(Arc::new(stored)),
        snapshots,
        last_snapshot_number,
        ..LiveLaunch::new(
            LiveTarget::Url {
                authority: authority.to_string(),
                start: "/".to_string(),
                display: format!("http://{authority}/"),
            },
            sessions.0.clone(),
        )
    })
    .await
}

/// gzip でほとんど縮まない文字列（`seed` ごとに違う）。
fn incompressible_text(size: usize, seed: u64) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut state = 0x9e37_79b9_7f4a_7c15u64 ^ seed.wrapping_mul(0x1234_5678_9abc_def1);
    (0..size)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            char::from(ALPHABET[(state % 64) as usize])
        })
        .collect()
}

/// 縮まないバイト列を base64 にしたもの（コメントの画像の代わり）。
fn incompressible_image(size: usize) -> String {
    use base64::Engine;
    let bytes: Vec<u8> = incompressible_text(size * 2, 99)
        .bytes()
        .collect::<Vec<u8>>()
        .chunks(2)
        .map(|pair| pair[0].wrapping_mul(31) ^ pair[1].wrapping_mul(7))
        .collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

async fn take_snapshot(running: &Running, kind: &str, html: &str) -> serde_json::Value {
    let taken = post_review(
        running,
        "api/snapshot",
        serde_json::json!({ "page": "/", "width": 390, "kind": kind, "html": html }),
    )
    .await;
    assert_eq!(taken.status(), StatusCode::OK);
    taken.json().await.unwrap()
}

async fn listed_ids(running: &Running) -> Vec<String> {
    get_review_json(running, "api/snapshots").await["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|snapshot| snapshot["id"].as_str().unwrap().to_string())
        .collect()
}

async fn add_page_comment_with_image(running: &Running, image: String) -> serde_json::Value {
    let added = post_review(
        running,
        "api/comment",
        serde_json::json!({
            "op": "add_page",
            "page": { "url": "/", "width": 390, "places": [page_place(1, "element")] },
            "body": "with an image",
            "image": image,
        }),
    )
    .await;
    assert_eq!(added.status(), StatusCode::OK);
    added.json().await.unwrap()
}

#[tokio::test]
async fn a_snapshot_taken_near_the_limit_drops_the_oldest_handed_one_from_the_choices() {
    let (authority, _dev) = start_dev_server().await;
    let sessions = Scratch::new("snapshot-limit-sessions");
    let running = start_stored_review(&authority, &sessions, 3000, Vec::new()).await;
    take_snapshot(&running, "start", &incompressible_text(1000, 1)).await;
    let handed = take_snapshot(&running, "handed", &incompressible_text(1000, 2)).await;
    let manual = take_snapshot(&running, "manual", &incompressible_text(1000, 3)).await;

    let newest = take_snapshot(&running, "manual", &incompressible_text(1000, 4)).await;

    let ids = listed_ids(&running).await;
    assert!(
        !ids.contains(&handed["id"].as_str().unwrap().to_string()),
        "{ids:?}"
    );
    assert!(
        ids.contains(&manual["id"].as_str().unwrap().to_string()),
        "{ids:?}"
    );
    assert_eq!(newest["unsaved"], false, "{newest}");
}

#[tokio::test]
async fn a_snapshot_with_no_room_beside_the_start_one_and_current_images_stays_usable_and_marked_unsaved()
 {
    let (authority, _dev) = start_dev_server().await;
    let sessions = Scratch::new("snapshot-no-room-sessions");
    let running = start_stored_review(&authority, &sessions, 3000, Vec::new()).await;
    take_snapshot(&running, "start", &incompressible_text(1200, 1)).await;
    add_page_comment_with_image(&running, incompressible_image(1200)).await;

    let taken = take_snapshot(&running, "manual", &incompressible_text(1200, 2)).await;

    let listed = get_review_json(&running, "api/snapshots").await;
    let entry = listed["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|snapshot| snapshot["id"] == taken["id"])
        .cloned()
        .unwrap();
    assert_eq!(taken["unsaved"], true, "{taken}");
    assert_eq!(entry["unsaved"], true, "{entry}");
    let body = get_review_json(
        &running,
        &format!("api/snapshot/{}", taken["id"].as_str().unwrap()),
    )
    .await;
    assert_eq!(body["html"], incompressible_text(1200, 2));
}

#[tokio::test]
async fn a_comment_image_with_no_room_is_reported_in_the_answer() {
    let (authority, _dev) = start_dev_server().await;
    let sessions = Scratch::new("image-no-room-sessions");
    let running = start_stored_review(&authority, &sessions, 1000, Vec::new()).await;

    let added = add_page_comment_with_image(&running, incompressible_image(1200)).await;

    assert_eq!(added["image_unsaved"], true, "{added}");
}

/// SSE を読み、`event: <name>` が届くまで待つ。届かなければ false。
async fn receive_event(events: &mut reqwest::Response, name: &str) -> bool {
    let wanted = format!("event: {name}");
    let mut received = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    while !received.contains(&wanted) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, events.chunk()).await {
            Ok(Ok(Some(chunk))) => received.push_str(&String::from_utf8_lossy(&chunk)),
            Ok(Ok(None) | Err(_)) | Err(_) => return false,
        }
    }
    true
}

#[tokio::test]
async fn a_comment_image_that_pushes_a_snapshot_out_tells_the_page_to_read_the_choices_again() {
    let (authority, _dev) = start_dev_server().await;
    let sessions = Scratch::new("image-pushes-sessions");
    let running = start_stored_review(&authority, &sessions, 2500, Vec::new()).await;
    take_snapshot(&running, "start", &incompressible_text(900, 1)).await;
    let manual = take_snapshot(&running, "manual", &incompressible_text(900, 2)).await;
    let mut events = http()
        .get(format!("{}api/events", running.review))
        .send()
        .await
        .unwrap();

    add_page_comment_with_image(&running, incompressible_image(1200)).await;

    assert!(receive_event(&mut events, "snapshots").await);
    let ids = listed_ids(&running).await;
    assert!(
        !ids.contains(&manual["id"].as_str().unwrap().to_string()),
        "{ids:?}"
    );
}

#[tokio::test]
async fn a_snapshot_taken_after_restoring_gets_an_id_no_restored_one_has() {
    let (authority, _dev) = start_dev_server().await;
    let sessions = Scratch::new("restored-ids-sessions");
    let restored = |number, kind| PageSnapshot {
        number,
        kind,
        page: "/".to_string(),
        width: 390,
        html: "<p>restored</p>".to_string(),
        description: None,
    };
    let running = start_stored_review(
        &authority,
        &sessions,
        kemi_core::session::FILES_LIMIT,
        vec![
            restored(1, SnapshotKind::Start),
            restored(3, SnapshotKind::Manual),
        ],
    )
    .await;

    let taken = take_snapshot(&running, "manual", "<p>new</p>").await;

    assert_eq!(
        listed_ids(&running).await,
        vec!["s1", "s3", taken["id"].as_str().unwrap()]
    );
    assert!(taken["id"] != "s1" && taken["id"] != "s3", "{taken}");
}

#[tokio::test]
async fn a_snapshot_taken_after_restoring_stays_when_the_rule_removes_a_file_that_could_not_be_read()
 {
    // 強制終了で途中まで書いたスナップショットのファイルは、復元で読めずに飛ばされるが
    // `<id>.files/` に残る。復元後の新しいスナップショットがその番号を使うと、20 MB の規則が
    // そのファイルを消したときに、新しいものが選択肢から消える（R-PAGE-SESSION）。
    let (authority, _dev) = start_dev_server().await;
    let sessions = Scratch::new("restored-unreadable-sessions");
    let snapshot = |number, kind, html: String| PageSnapshot {
        number,
        kind,
        page: "/".to_string(),
        width: 390,
        html,
        description: None,
    };
    let start = snapshot(1, SnapshotKind::Start, incompressible_text(900, 1));
    {
        let open = kemi_core::session::SessionStore::new(sessions.0.clone())
            .create(stored_session_info(&authority, &sessions))
            .unwrap();
        let none = std::collections::BTreeSet::new();
        open.save_snapshot(&start, &none);
        let handed = open.save_snapshot(
            &snapshot(2, SnapshotKind::Handed, "<p>handed</p>".to_string()),
            &none,
        );
        let kemi_core::session::FileWritten::Saved(path) = handed.written else {
            panic!("not saved: {:?}", handed.written);
        };
        std::fs::write(path, incompressible_text(1500, 3)).unwrap();
    }
    let running = start_stored_review(&authority, &sessions, 3000, vec![start]).await;

    let taken = take_snapshot(&running, "manual", &incompressible_text(1200, 2)).await;

    assert_eq!(taken["unsaved"], false, "{taken}");
    assert_eq!(
        listed_ids(&running).await,
        vec!["s1", taken["id"].as_str().unwrap()]
    );
}

#[tokio::test]
async fn a_reply_with_variants_or_applied_is_refused_as_not_supported_yet_in_a_live_review() {
    let (authority, _dev) = start_dev_server().await;
    let agent_listener = kemi_server::bind_agent_listener().await.unwrap();
    let agent_port = agent_listener.local_addr().unwrap().port();
    let _running = start_live(LiveLaunch {
        agent: Some(kemi_server::AgentParams {
            listener: agent_listener,
            token: "agent-token".into(),
            review: "01K5LIVE".into(),
        }),
        ..LiveLaunch::new(
            LiveTarget::Url {
                authority: authority.clone(),
                start: "/".into(),
                display: format!("http://{authority}/"),
            },
            std::env::temp_dir(),
        )
    })
    .await;

    for (field, value) in [
        (
            "variants",
            serde_json::json!([{ "label": "A", "replace": [], "css": "" }]),
        ),
        (
            "applied",
            serde_json::json!({ "reply_id": "r1", "variant_id": "A" }),
        ),
    ] {
        let mut write = serde_json::json!({ "type": "reply", "comment_id": "c1", "body": "ideas" });
        write[field] = value;
        let response = http()
            .post(format!("http://127.0.0.1:{agent_port}/a/agent-token/reply"))
            .json(&serde_json::json!({ "writes": [write] }))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), 400);
        let answer: serde_json::Value = response.json().await.unwrap();
        let error = answer["error"].as_str().unwrap();
        assert!(
            error.contains(field) && error.contains("not supported yet"),
            "{error}"
        );
    }
}

// ---- 見張りを作れないとき（R-LIVE） ----

/// サーバが起動側に知らせたことを記録する。
#[derive(Default)]
struct RecordingNotices(std::sync::Mutex<Vec<Notice>>);

impl NoticeSink for RecordingNotices {
    fn notify(&self, notice: Notice) {
        self.0.lock().unwrap().push(notice);
    }
}

/// ファイルの無いソースのうち、コードの見方が `path` を見張るもの。
struct WatchingSource(std::path::PathBuf);

impl ReviewSource for WatchingSource {
    fn content_side(
        &self,
        file_id: &str,
        side: kemi_core::domain::review::Side,
    ) -> Result<Option<Vec<u8>>, SourceError> {
        EmptySource.content_side(file_id, side)
    }

    fn review(&self) -> Result<ReviewMeta, SourceError> {
        EmptySource.review()
    }

    fn content(&self, file_id: &str) -> Result<FileContent, SourceError> {
        EmptySource.content(file_id)
    }

    fn watch_paths(&self) -> Vec<std::path::PathBuf> {
        vec![self.0.clone()]
    }
}

/// 作る `index` 回目（0 から）の見張りだけを断り、ほかは作れて何も届けない見張りにする。
fn refusing_only(index: u64) -> kemi_server::CreateWatcher {
    let made = Arc::new(AtomicU64::new(0));
    Arc::new(move |_| {
        if made.fetch_add(1, Ordering::SeqCst) == index {
            Err(notify::Error::generic("no watcher in this test"))
        } else {
            Ok(Box::new(notify::NullWatcher))
        }
    })
}

/// `watcher` で `--live index.html` を起動し、`api/review` の `watcher_unavailable` と、止めた後の
/// 見張りを作れなかった知らせが指す見方を返す。
async fn live_file_watch_state(
    watcher: kemi_server::CreateWatcher,
) -> (serde_json::Value, Vec<WatchedView>) {
    let root = Scratch::new("one-watcher");
    root.write("index.html", "<!doctype html><title>page</title>");
    let notices = Arc::new(RecordingNotices::default());
    let mut running = start_live(LiveLaunch {
        source: Arc::new(WatchingSource(root.0.join("index.html"))),
        notices: notices.clone(),
        watcher,
        ..LiveLaunch::new(
            LiveTarget::File {
                path: "index.html".to_string(),
            },
            root.0.clone(),
        )
    })
    .await;
    assert_eq!(open_as_page(&running, "/index.html").await.status(), 200);
    let review = get_review_json(&running, "api/review").await;

    // 止めると両方の見張りのスレッドを回収するので、その後は知らせが出揃っている。
    running.task.abort();
    let _ = (&mut running.task).await;
    let unwatched = notices
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|notice| {
            if let Notice::ChangesNotWatched { view, .. } = notice {
                Some(*view)
            } else {
                None
            }
        })
        .collect();
    (review["watcher_unavailable"].clone(), unwatched)
}

#[tokio::test]
async fn a_live_file_review_whose_code_view_is_unwatched_tells_the_page() {
    // コードの見方の見張りは、ページの見方の見張りより先に作る。
    let (unavailable, notices) = live_file_watch_state(refusing_only(0)).await;
    assert_eq!(unavailable, true);
    assert_eq!(notices, [WatchedView::Code]);
}

#[tokio::test]
async fn a_live_file_review_whose_page_view_alone_is_unwatched_does_not_tell_the_page() {
    let (unavailable, notices) = live_file_watch_state(refusing_only(1)).await;
    assert_eq!(unavailable, false);
    assert_eq!(notices, [WatchedView::Page]);
}

#[tokio::test]
async fn a_live_file_review_without_watchers_reports_the_code_view() {
    let (unavailable, notices) = live_file_watch_state(Arc::new(|_| {
        Err(notify::Error::generic("no watcher in this test"))
    }))
    .await;
    assert_eq!(unavailable, true);
    assert_eq!(notices, [WatchedView::Code]);
}

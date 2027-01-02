//! 待ち受けと URL を決める環境変数（R-SERVE、R-INPUT-6、R-PAGE-PROXY）。

use std::net::{Ipv4Addr, SocketAddr, TcpListener};

use super::*;

const NAME: &str = "myhost";

/// テストが待ち受けるポート。OS が選ぶ空きポートの範囲（Linux 32768〜、Windows 49152〜）の外。
const FIRST: u16 = 18431;
const SECOND: u16 = FIRST + 1;

/// このテストだけが使うループバックのアドレス。ほかのテストや、同時に走る別の cargo test が
/// 同じ番号を待ち受けても、範囲の番号の空きに響かない。
fn own_loopback() -> Ipv4Addr {
    let pid = std::process::id();
    let serial = COUNTER.fetch_add(1, Ordering::SeqCst);
    Ipv4Addr::new(
        127,
        1 + (serial % 250) as u8,
        (pid / 254 % 256) as u8,
        1 + (pid % 254) as u8,
    )
}

fn worktree_command(
    dir: &TempDir,
    state: &TempDir,
    env: &[(&str, &str)],
    args: &[&str],
) -> Command {
    let mut command = kemi_command(&dir.path, &state.path);
    command
        .args(["--worktree", "--no-open"])
        .args(args)
        .envs(env.iter().copied());
    command
}

fn range(first: u16, last: u16) -> String {
    format!("{first}-{last}")
}

fn port_of(url: &str) -> u16 {
    url.split("//")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .and_then(|authority| authority.rsplit(':').next())
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("no port in {url}"))
}

/// 終了コード 2 で終わり、URL の行を出さなかった kemi の stderr。
#[track_caller]
fn refused_stderr(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(output.stdout.is_empty());
    assert!(!stderr.contains("kemi: http"), "{stderr}");
    assert!(!contains_japanese(&stderr), "{stderr}");
    stderr
}

/// 名前 `NAME` を `address` に引くクライアントに替える。
fn resolve_name(kemi: &mut Kemi, address: Ipv4Addr) {
    let port = port_of(&kemi.url);
    kemi.client = reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .resolve(NAME, SocketAddr::from((address, port)))
        .build()
        .unwrap();
}

// ---- 待ち受けアドレス ----

#[tokio::test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
async fn kemi_bind_sets_the_listen_address_without_a_warning_on_loopback() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);

    let mut kemi = Kemi::start(&mut worktree_command(
        &dir,
        &state,
        &[("KEMI_BIND", "127.0.0.2")],
        &[],
    ));

    assert!(
        kemi.url.starts_with("http://127.0.0.2:"),
        "the URL must use KEMI_BIND: {}",
        kemi.url
    );
    kemi.wait_serving().await;
    let mut after_url = String::new();
    kemi.stderr.read_line(&mut after_url).unwrap();
    assert!(!after_url.contains("exposed on the LAN"), "{after_url}");
}

#[test]
fn kemi_bind_beyond_loopback_warns_after_the_url() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);

    let mut kemi = Kemi::start(&mut worktree_command(
        &dir,
        &state,
        &[("KEMI_BIND", "0.0.0.0")],
        &[],
    ));

    let mut warning = String::new();
    kemi.stderr.read_line(&mut warning).unwrap();
    assert!(
        warning.starts_with("kemi: exposed on the LAN;"),
        "{warning}"
    );
}

#[tokio::test]
async fn the_bind_flag_wins_over_kemi_bind() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);

    let kemi = Kemi::start(&mut worktree_command(
        &dir,
        &state,
        &[("KEMI_BIND", "127.0.0.2")],
        &["--bind", "127.0.0.1"],
    ));

    assert!(kemi.url.starts_with("http://127.0.0.1:"), "{}", kemi.url);
    kemi.wait_serving().await;
}

// ---- ポートの範囲 ----

#[tokio::test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
async fn the_lowest_free_port_of_the_range_is_used() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let address = own_loopback();
    let (bind, ports) = (address.to_string(), range(FIRST, FIRST + 9));
    let env = [
        ("KEMI_BIND", bind.as_str()),
        ("KEMI_PORT_RANGE", ports.as_str()),
    ];

    let first = Kemi::start(&mut worktree_command(&dir, &state, &env, &[]));
    let second = Kemi::start(&mut worktree_command(&dir, &state, &env, &[]));

    assert!(
        first.url.starts_with(&format!("http://{address}:{FIRST}/")),
        "{}",
        first.url
    );
    assert_eq!(port_of(&second.url), SECOND);
    second.wait_serving().await;
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
fn a_range_with_every_port_in_use_refuses_to_start() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let address = own_loopback();
    let _first = TcpListener::bind((address, FIRST)).unwrap();
    let _second = TcpListener::bind((address, SECOND)).unwrap();

    let output = run_command(
        &mut worktree_command(
            &dir,
            &state,
            &[
                ("KEMI_BIND", &address.to_string()),
                ("KEMI_PORT_RANGE", &range(FIRST, SECOND)),
            ],
            &[],
        ),
        None,
    );

    assert_eq!(
        refused_stderr(&output),
        format!(
            "kemi: no free port in KEMI_PORT_RANGE {FIRST}-{SECOND} on {address}; \
             `kemi ps` lists kemi's reviews, and other programs may hold the rest\n"
        )
    );
}

/// 使用中でない失敗（ここでは、このマシンに無いアドレス）を、番号が埋まっているとだけ伝えない。
#[test]
fn a_range_on_an_address_this_machine_does_not_have_tells_the_error_of_the_last_port() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);

    let output = run_command(
        &mut worktree_command(
            &dir,
            &state,
            // TEST-NET-1（RFC 5737）。どのマシンにも付いていない。
            &[
                ("KEMI_BIND", "192.0.2.1"),
                ("KEMI_PORT_RANGE", &range(FIRST, SECOND)),
            ],
            &[],
        ),
        None,
    );

    let stderr = refused_stderr(&output);
    let reason = stderr
        .strip_prefix(&format!(
            "kemi: no free port in KEMI_PORT_RANGE {FIRST}-{SECOND} on 192.0.2.1; \
             `kemi ps` lists kemi's reviews, and other programs may hold the rest (port {SECOND}: "
        ))
        .and_then(|rest| rest.strip_suffix(")\n"));
    assert!(
        reason.is_some_and(|reason| !reason.is_empty() && !reason.contains('\n')),
        "{stderr}"
    );
}

/// 範囲を使わない起動では、待ち受けられない理由をそのまま伝える。
#[test]
fn a_port_given_by_a_flag_is_refused_without_mentioning_the_range() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);

    for port in [FIRST, 0] {
        let output = run_command(
            &mut worktree_command(
                &dir,
                &state,
                &[
                    ("KEMI_BIND", "192.0.2.1"),
                    ("KEMI_PORT_RANGE", &range(FIRST, SECOND)),
                ],
                &["--port", &port.to_string()],
            ),
            None,
        );

        let stderr = refused_stderr(&output);
        assert!(
            stderr.starts_with(&format!("kemi: cannot listen on 192.0.2.1:{port}: ")),
            "{stderr}"
        );
    }
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
fn an_explicit_port_zero_leaves_the_range_to_others() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let address = own_loopback();

    let kemi = Kemi::start(&mut worktree_command(
        &dir,
        &state,
        &[
            ("KEMI_BIND", &address.to_string()),
            ("KEMI_PORT_RANGE", &range(FIRST, SECOND)),
        ],
        &["--port", "0"],
    ));

    let port = port_of(&kemi.url);
    assert!(!(FIRST..=SECOND).contains(&port), "{}", kemi.url);
}

/// 番号が 1 つだけの範囲でもレビューが始まり、`kemi wait` がつながる。
#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
fn the_agent_listener_follows_none_of_the_variables() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let address = own_loopback();
    let mut kemi = Kemi::start(&mut worktree_command(
        &dir,
        &state,
        &[
            ("KEMI_BIND", &address.to_string()),
            ("KEMI_PUBLIC_HOST", NAME),
            ("KEMI_PORT_RANGE", &range(FIRST, FIRST)),
        ],
        &[],
    ));
    let id = kemi.review_id();

    let output = run_command(
        kemi_command(&dir.path, &state.path).args(["wait", &id, "--timeout", "1"]),
        None,
    );

    assert_eq!(port_of(&kemi.url), FIRST);
    // 3 は、つながって待った後の時間切れ。つながらなければ 2。
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let endpoint =
        std::fs::read_to_string(endpoint_dir(&state.path).join(format!("{id}.endpoint"))).unwrap();
    let endpoint: serde_json::Value = serde_json::from_str(&endpoint).unwrap();
    assert_ne!(endpoint["port"], FIRST, "{}", endpoint["port"]);
}

// ---- --live の中継 ----

fn live_command(dir: &TempDir, state: &TempDir, bind: Ipv4Addr, ports: &str) -> Command {
    let mut command = kemi_command(&dir.path, &state.path);
    command
        .args(["--live", LIVE_URL, "--no-open"])
        .env("KEMI_BIND", bind.to_string())
        .env("KEMI_PORT_RANGE", ports);
    command
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
fn the_relay_takes_the_next_port_of_the_range() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let address = own_loopback();

    let mut kemi = Kemi::start(&mut live_command(
        &dir,
        &state,
        address,
        &range(FIRST, SECOND),
    ));

    assert_eq!(port_of(&kemi.url), FIRST);
    assert_eq!(kemi.live_url(), format!("http://{address}:{SECOND}/app"));
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
fn a_range_that_runs_out_at_the_relay_refuses_to_start() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);

    let output = run_command(
        &mut live_command(&dir, &state, own_loopback(), &range(FIRST, FIRST)),
        None,
    );

    let stderr = refused_stderr(&output);
    assert!(
        stderr.starts_with(&format!(
            "kemi: no free port in KEMI_PORT_RANGE {FIRST}-{FIRST} on "
        )),
        "{stderr}"
    );
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
fn a_port_given_for_the_relay_is_not_taken_by_the_review_page() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let mut command = live_command(&dir, &state, own_loopback(), &range(FIRST, SECOND));

    let mut kemi = Kemi::start(command.args(["--live-port", &FIRST.to_string()]));

    assert_eq!(port_of(&kemi.url), SECOND);
    assert_eq!(port_of(&kemi.live_url()), FIRST);
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
fn an_explicit_live_port_zero_leaves_the_range_to_the_review_page() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let mut command = live_command(&dir, &state, own_loopback(), &range(FIRST, FIRST));

    let mut kemi = Kemi::start(command.args(["--live-port", "0"]));

    assert_eq!(port_of(&kemi.url), FIRST);
    assert_ne!(port_of(&kemi.live_url()), FIRST);
}

// ---- 公開用のホスト名 ----

#[tokio::test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
async fn a_review_opened_by_the_public_host_takes_comments_and_the_submit() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let address = own_loopback();
    let mut kemi = Kemi::start(&mut worktree_command(
        &dir,
        &state,
        &[
            ("KEMI_BIND", &address.to_string()),
            ("KEMI_PUBLIC_HOST", NAME),
            ("KEMI_PORT_RANGE", &range(FIRST, SECOND)),
        ],
        &[],
    ));
    assert!(
        kemi.url.starts_with(&format!("http://{NAME}:{FIRST}/s/")),
        "{}",
        kemi.url
    );
    let id = kemi.review_id();
    resolve_name(&mut kemi, address);

    let listed = ps_json(&dir.path, &state.path, &[]);
    assert_eq!(ps_row(&listed, &id)["url"], kemi.url);
    let file = file_id(&kemi.review_json().await, "a.txt");
    let comment = kemi
        .post(
            "api/comment",
            serde_json::json!({
                "op": "add", "file_id": file, "side": "new",
                "start_line": 1, "end_line": 1, "body": "by name"
            }),
        )
        .await;
    assert_eq!(comment.status(), 200);
    kemi.submit("approved").await;

    let (status, stdout) = kemi.wait();
    assert_eq!(status.code(), Some(0));
    assert!(stdout.contains("by name"), "{stdout}");
}

#[test]
fn the_live_url_and_kemi_ps_show_the_public_host_on_loopback_too() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let mut kemi = Kemi::start(
        kemi_command(&dir.path, &state.path)
            .args(["--live", LIVE_URL, "--no-open"])
            .env("KEMI_PUBLIC_HOST", NAME),
    );
    let id = kemi.review_id();
    let live = kemi.live_url();

    let listed = ps_json(&dir.path, &state.path, &[]);

    assert!(kemi.url.starts_with("http://myhost:"), "{}", kemi.url);
    assert!(live.starts_with("http://myhost:"), "{live}");
    assert_eq!(ps_row(&listed, &id)["url"], kemi.url);
    assert_eq!(ps_row(&listed, &id)["live_url"], live);
}

#[test]
fn the_review_starts_only_with_a_public_host_that_browsers_open_as_written() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    for host in [
        "0.0.0.0",
        "192.0.2.300",
        "123",
        "0x7f000001",
        "devbox.0x10",
        "-myhost",
        "my..host",
        "myhost.",
    ] {
        let output = run_command(
            &mut worktree_command(&dir, &state, &[("KEMI_PUBLIC_HOST", host)], &[]),
            None,
        );

        let stderr = refused_stderr(&output);
        assert!(
            stderr.starts_with(&format!("kemi: invalid KEMI_PUBLIC_HOST={host}: ")),
            "{stderr}"
        );
    }
    for host in ["192.0.2.10", "0x10.example", "devbox.0xg"] {
        let kemi = Kemi::start(&mut worktree_command(
            &dir,
            &state,
            &[("KEMI_PUBLIC_HOST", host)],
            &[],
        ));

        assert!(
            kemi.url.starts_with(&format!("http://{host}:")),
            "{}",
            kemi.url
        );
    }
}

// ---- 値の検査と、読まない起動 ----

#[test]
fn an_invalid_variable_is_named_with_its_value_before_any_url() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    for (name, value) in [
        ("KEMI_PORT_RANGE", "abc"),
        ("KEMI_PORT_RANGE", "8000"),
        ("KEMI_BIND", "localhost"),
        ("KEMI_PUBLIC_HOST", "http://myhost"),
        ("KEMI_NO_OPEN", "true"),
    ] {
        // `--no-open` があると `KEMI_NO_OPEN` は読まれないので、ここでは付けない。
        let output = run_command(
            kemi_command(&dir.path, &state.path)
                .arg("--worktree")
                .env(name, value),
            None,
        );

        let stderr = refused_stderr(&output);
        assert!(
            stderr.contains(name) && stderr.contains(value),
            "{name}={value}: {stderr}"
        );
    }
}

#[test]
fn an_invalid_variable_does_not_stop_a_review_whose_flags_override_it() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);

    let kemi = Kemi::start(&mut worktree_command(
        &dir,
        &state,
        &[
            ("KEMI_BIND", "localhost"),
            ("KEMI_PORT_RANGE", "abc"),
            ("KEMI_NO_OPEN", "true"),
        ],
        &["--bind", "127.0.0.1", "--port", "0"],
    ));

    assert!(kemi.url.starts_with("http://127.0.0.1:"), "{}", kemi.url);
}

#[test]
fn an_invalid_range_stops_a_live_review_until_both_ports_have_flags() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);
    let live = |ports: &[&str]| {
        let mut command = live_command(&dir, &state, Ipv4Addr::LOCALHOST, "abc");
        command.args(ports);
        command
    };

    let refused = run_command(&mut live(&["--port", "0"]), None);
    let mut started = Kemi::start(&mut live(&["--port", "0", "--live-port", "0"]));

    assert!(refused_stderr(&refused).contains("KEMI_PORT_RANGE=abc"));
    assert!(started.live_url().starts_with("http://127.0.0.1:"));
}

#[test]
fn empty_variables_start_the_review_with_the_defaults() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    worktree_fixture(&dir);

    let kemi = Kemi::start(&mut worktree_command(
        &dir,
        &state,
        &SERVE_VARIABLES.map(|name| (name, "")),
        &[],
    ));

    assert!(kemi.url.starts_with("http://127.0.0.1:"), "{}", kemi.url);
}

#[test]
fn launches_that_serve_no_review_ignore_invalid_variables() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    dir.write("manifest.json", MANIFEST);
    craft_session(
        &state.path,
        "01HF7YAT00AAAAAAAAAAAAAAAA",
        SessionMode::Worktree,
        "Working tree changes",
    );
    let run = |args: &[&str], invalid: bool| {
        let mut command = kemi_command(&dir.path, &state.path);
        command.args(args);
        if invalid {
            command.envs(SERVE_VARIABLES.map(|name| (name, "not valid")));
        }
        let output = run_command(&mut command, None);
        (output.status.code(), output.stdout, output.stderr)
    };

    for args in [
        &["manifest.json", "--digest"][..],
        &["--result"],
        &["ps"],
        &["wait", "01HF7YAT00ZZZZZZZZZZZZZZZZ"],
        // 端末でないので、一覧を出すだけで終わる。
        &["--resume"],
        &["--version"],
    ] {
        assert_eq!(run(args, true), run(args, false), "kemi {args:?}");
    }
    assert_eq!(run(&["manifest.json", "--digest"], true).0, Some(0));
    assert_eq!(run(&["--resume"], true).0, Some(0));
}

// ---- --resume ----

#[cfg(unix)]
#[tokio::test]
#[cfg_attr(target_os = "macos", ignore = "macOS の lo0 には 127.0.0.1 しか無い")]
async fn a_resumed_review_follows_the_variables() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    let (kemi, id) = start_live_review(&dir, &state);
    kemi.wait_serving().await;
    kemi.add_live_comment("keep").await;
    signal(&kemi.child, "-INT");
    kemi.wait_with_stderr();
    let address = own_loopback();
    let resume = |variables: &[(&str, &str)]| {
        let mut command = kemi_command(&dir.path, &state.path);
        command
            .args(["--resume", &id, "--no-open"])
            .envs(variables.iter().copied());
        command
    };

    let refused = run_command(&mut resume(&[("KEMI_PORT_RANGE", "abc")]), None);
    let mut resumed = Kemi::start(&mut resume(&[
        ("KEMI_BIND", &address.to_string()),
        ("KEMI_PUBLIC_HOST", NAME),
        ("KEMI_PORT_RANGE", &range(FIRST, SECOND)),
    ]));

    assert!(refused_stderr(&refused).contains("KEMI_PORT_RANGE"));
    assert!(
        resumed.url.starts_with(&format!("http://{NAME}:{FIRST}/")),
        "{}",
        resumed.url
    );
    assert_eq!(resumed.live_url(), format!("http://{NAME}:{SECOND}/app"));
}

#[cfg(unix)]
#[tokio::test]
async fn an_invalid_range_stops_a_resumed_live_review_until_both_ports_have_flags() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    let (kemi, id) = start_live_review(&dir, &state);
    kemi.wait_serving().await;
    kemi.add_live_comment("keep").await;
    signal(&kemi.child, "-INT");
    kemi.wait_with_stderr();
    let resume = |ports: &[&str]| {
        let mut command = kemi_command(&dir.path, &state.path);
        command
            .args(["--resume", &id, "--no-open"])
            .args(ports)
            .env("KEMI_PORT_RANGE", "abc");
        command
    };

    let refused = run_command(&mut resume(&["--port", "0"]), None);
    let mut resumed = Kemi::start(&mut resume(&["--port", "0", "--live-port", "0"]));

    assert!(refused_stderr(&refused).contains("KEMI_PORT_RANGE=abc"));
    assert!(resumed.live_url().starts_with("http://127.0.0.1:"));
}

#[test]
fn a_resumed_review_without_a_live_page_ignores_an_invalid_range_once_its_port_has_a_flag() {
    let (dir, state) = (TempDir::new(), TempDir::new());
    let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
    craft_session(
        &state.path,
        id,
        SessionMode::Worktree,
        "Working tree changes",
    );

    let kemi = Kemi::start(
        kemi_command(&dir.path, &state.path)
            .args(["--resume", id, "--no-open", "--port", "0"])
            .env("KEMI_PORT_RANGE", "abc"),
    );

    assert!(kemi.url.starts_with("http://127.0.0.1:"), "{}", kemi.url);
}

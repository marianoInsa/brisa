use std::process::Command;

#[test]
fn cli_version_and_help_succeed() {
    let bin = env!("CARGO_BIN_EXE_brisa");
    let data_root = std::env::temp_dir().join(format!(
        "brisa-cli-smoke-data-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let run = |args: &[&str]| {
        Command::new(bin)
            .env("XDG_DATA_HOME", &data_root)
            .env("LOCALAPPDATA", &data_root)
            .args(args)
            .output()
            .expect("run brisa")
    };

    let ver = run(&["--version"]);
    assert!(ver.status.success());
    let stdout = String::from_utf8_lossy(&ver.stdout);
    assert!(stdout.starts_with("brisa "));

    let help = run(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--idle-probe"));

    let json = run(&["--json"]);
    assert!(json.status.success());
    assert!(String::from_utf8_lossy(&json.stdout).contains("\"schema_version\":1"));

    let plain = run(&["--plain"]);
    assert!(plain.status.success());
    assert!(String::from_utf8_lossy(&plain.stdout).contains("bootstrap"));

    let probe = run(&["--idle-probe", "1"]);
    assert!(probe.status.success());

    let bad = run(&["--flag-inexistente"]);
    assert!(!bad.status.success());
    let _ = std::fs::remove_dir_all(&data_root);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_internal_tdd_sandbox_enforces_readonly_tests() {
    let bin = env!("CARGO_BIN_EXE_brisa");
    let base = std::env::temp_dir().join(format!("brisa-cli-ll-{}", std::process::id()));
    let ro = base.join("tests");
    let rw = base.join("src");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&ro).unwrap();
    std::fs::create_dir_all(&rw).unwrap();
    let test_file = ro.join("t.rs");
    let src_file = rw.join("lib.rs");
    std::fs::write(&test_file, "#[test] fn t() {}\n").unwrap();
    std::fs::write(&src_file, "pub fn f() {}\n").unwrap();

    let ro_attempt = Command::new(bin)
        .args([
            "--internal-tdd-sandbox",
            "--ro",
            ro.to_str().unwrap(),
            "--rw",
            rw.to_str().unwrap(),
            "--",
            "sh",
            "-c",
            &format!("echo hack >> {}", test_file.display()),
        ])
        .output()
        .expect("sandbox ro");
    assert!(!ro_attempt.status.success());
    assert_eq!(
        std::fs::read_to_string(&test_file).unwrap(),
        "#[test] fn t() {}\n"
    );

    let rw_attempt = Command::new(bin)
        .args([
            "--internal-tdd-sandbox",
            "--ro",
            ro.to_str().unwrap(),
            "--rw",
            rw.to_str().unwrap(),
            "--",
            "sh",
            "-c",
            &format!("echo ok >> {}", src_file.display()),
        ])
        .output()
        .expect("sandbox rw");
    assert!(rw_attempt.status.success());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn e2e_plain_one_shot_executes_read_file_persists_session_and_resumes() {
    use bytes::Bytes;
    use http_body_util::Full;
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper::{Request, Response};
    use hyper_util::rt::TokioIo;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let bin = env!("CARGO_BIN_EXE_brisa");
    let root = std::env::temp_dir().join(format!("brisa-e2e-{}", std::process::id()));
    let ws = root.join("ws");
    let data = root.join("data");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(ws.join("hello.txt"), "contenido secreto de prueba\n").unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let (addr, shutdown_tx) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        let turn_counter = Arc::new(AtomicUsize::new(0));

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break; };
                        let counter = Arc::clone(&turn_counter);
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let svc = service_fn(move |_req: Request<hyper::body::Incoming>| {
                                let n = counter.fetch_add(1, Ordering::SeqCst);
                                async move {
                                    let body = if n == 0 {
                                        // Turno 1: solicita tool read_file
                                        concat!(
                                            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"hello.txt\\\"}\"}}]},\"finish_reason\":null}]}\n\n",
                                            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5}}\n\n",
                                            "data: [DONE]\n\n"
                                        )
                                    } else {
                                        // Turno 2 y posteriores: respuesta final
                                        concat!(
                                            "data: {\"choices\":[{\"delta\":{\"content\":\"Leido ok\"},\"finish_reason\":null}]}\n\n",
                                            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":20,\"completion_tokens\":4}}\n\n",
                                            "data: [DONE]\n\n"
                                        )
                                    };
                                    Ok::<_, hyper::Error>(
                                        Response::builder()
                                            .status(200)
                                            .header("content-type", "text/event-stream")
                                            .body(Full::new(Bytes::from_static(body.as_bytes())))
                                            .unwrap(),
                                    )
                                }
                            });
                            let _ = http1::Builder::new().serve_connection(io, svc).await;
                        });
                    }
                }
            }
        });

        (addr, tx)
    });

    let base_url = format!("http://{addr}");
    // Ejecutamos Command::output en hilo bloqueante mientras el runtime corre el servidor mock.
    let bin_p = bin.to_string();
    let ws_p = ws.clone();
    let data_p = data.clone();
    let base_url_c = base_url.clone();

    let out = rt.block_on(async move {
        tokio::task::spawn_blocking(move || {
            Command::new(bin_p)
                .current_dir(&ws_p)
                .env("XDG_DATA_HOME", &data_p)
                .env("LOCALAPPDATA", &data_p)
                .env("OPENAI_COMPAT_API_KEY", "test-key-123")
                .args([
                    "--plain",
                    "--provider",
                    "openai-compat",
                    "--base-url",
                    &base_url_c,
                    "-p",
                    "Lee hello.txt",
                ])
                .output()
                .expect("e2e plain")
        })
        .await
        .unwrap()
    });

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Leido ok"), "stdout: {stdout}");

    // Verificar --list-sessions y --resume / --fork.
    let list_out = Command::new(bin)
        .current_dir(&ws)
        .env("XDG_DATA_HOME", &data)
        .env("LOCALAPPDATA", &data)
        .args(["--json", "--list-sessions"])
        .output()
        .expect("list-sessions");
    assert!(list_out.status.success());
    let list_json: serde_json::Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let sid = list_json["sessions"][0]["session_id"]
        .as_str()
        .expect("session_id")
        .to_string();

    let ws_fork = ws.clone();
    let data_fork = data.clone();
    let fork_out = rt.block_on(async move {
        let bin_p = bin.to_string();
        let ws_p = ws_fork;
        let data_p = data_fork;
        let sid_c = sid;
        let base_url_c = base_url;
        tokio::task::spawn_blocking(move || {
            Command::new(bin_p)
                .current_dir(&ws_p)
                .env("XDG_DATA_HOME", &data_p)
                .env("LOCALAPPDATA", &data_p)
                .env("OPENAI_COMPAT_API_KEY", "test-key-123")
                .args([
                    "--json",
                    "--provider",
                    "openai-compat",
                    "--base-url",
                    &base_url_c,
                    "--fork",
                    &sid_c,
                    "-p",
                    "Continuar",
                ])
                .output()
                .expect("e2e fork")
        })
        .await
        .unwrap()
    });
    assert!(
        fork_out.status.success(),
        "fork stderr: {}",
        String::from_utf8_lossy(&fork_out.stderr)
    );

    // Verificar que usage-YYYY-MM.jsonl fue creado bajo <data>/brisa/usage/.
    let usage_dir = data.join("brisa").join("usage");
    assert!(usage_dir.exists());
    let usage_files: Vec<_> = std::fs::read_dir(&usage_dir)
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(!usage_files.is_empty());
    // Verificar que no se creó .brisa dentro del workspace.
    assert!(!ws.join(".brisa").exists());

    let _ = shutdown_tx.send(());
    let _ = std::fs::remove_dir_all(&root);
}

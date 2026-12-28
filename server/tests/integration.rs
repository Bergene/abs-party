use abs_party::{build_app, config::Config};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;
use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};

fn test_config() -> Config {
    Config::for_test()
}

// --- HTTP endpoint tests ---

#[tokio::test]
async fn health_returns_ok() {
    let app = build_app(test_config());
    let resp = app
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn config_endpoint_returns_public_abs_url() {
    let mut cfg = test_config();
    cfg.abs_base_url = "http://audiobookshelf:80".into();
    cfg.abs_public_url = "https://my.abs.example".into();

    let app = build_app(cfg);
    let resp = app
        .oneshot(Request::builder().uri("/api/config").body(Body::empty()).unwrap())
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);

    let body = http_body_util::BodyExt::collect(resp.into_body())
        .await
        .unwrap()
        .to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["abs_base_url"], "https://my.abs.example");
}

#[tokio::test]
async fn unknown_route_returns_404_or_fallback() {
    let app = build_app(test_config());
    let resp = app
        .oneshot(Request::builder().uri("/nonexistent-path").body(Body::empty()).unwrap())
        .await
        .unwrap();
    // Static file fallback returns 404 when static dir doesn't exist
    assert!(resp.status().is_client_error() || resp.status().is_success());
}

/// After an update, browsers must not keep running the old SPA against the new server
#[tokio::test]
async fn only_hashed_assets_are_cached_without_revalidation() {
    let dir = std::env::temp_dir().join(format!("abs-party-static-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("index.html"), "<html>").unwrap();
    std::fs::write(dir.join("assets/index-abc.js"), "x").unwrap();
    for (path, expected) in [
        ("/", "no-cache"),
        ("/room/abcd1234", "no-cache"),
        ("/api/config", "no-cache"),
        ("/assets/index-abc.js", "public, max-age=31536000, immutable"),
        ("/assets/index-gone.js", "no-cache"),
    ] {
        let mut cfg = test_config();
        cfg.static_dir = dir.to_str().unwrap().into();
        let resp = build_app(cfg).oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(resp.headers()["cache-control"], expected, "{path}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

// --- Login / token refresh ---

/// Fake ABS 3: no `user.token`; the refresh token is only in the body if asked for
async fn spawn_fake_abs_auth() -> String {
    use axum::{http::HeaderMap, response::IntoResponse, routing::post, Json};
    fn user(access: &str, refresh: Option<&str>) -> Json<serde_json::Value> {
        Json(serde_json::json!({ "user": {
            "id": "u1", "username": "alice", "accessToken": access, "refreshToken": refresh
        }}))
    }
    let app = axum::Router::new()
        .route("/login", post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
            match body["password"].as_str() {
                Some("right") => {
                    let wants_tokens = headers.get("x-return-tokens").is_some_and(|v| v == "true");
                    user("access-1", wants_tokens.then_some("refresh-1")).into_response()
                }
                Some("too-often") => StatusCode::TOO_MANY_REQUESTS.into_response(),
                // What ABS before 2.26 answers
                Some("old-abs") => Json(serde_json::json!({ "user": { "id": "u1", "username": "alice", "token": "t" } })).into_response(),
                _ => StatusCode::UNAUTHORIZED.into_response(),
            }
        }))
        .route("/auth/refresh", post(|headers: HeaderMap| async move {
            match headers.get("x-refresh-token").and_then(|v| v.to_str().ok()) {
                Some("refresh-1") => user("access-2", Some("refresh-2")).into_response(),
                _ => StatusCode::UNAUTHORIZED.into_response(),
            }
        }))
        .route("/logout", post(|headers: HeaderMap| async move {
            if headers.get("x-refresh-token").is_some_and(|v| v == "refresh-1") { StatusCode::OK } else { StatusCode::BAD_REQUEST }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn post_json(abs_url: &str, path: &str, body: serde_json::Value) -> (StatusCode, serde_json::Value) {
    let mut cfg = test_config();
    cfg.abs_base_url = abs_url.into();
    let req = Request::post(path).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let resp = build_app(cfg).oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = http_body_util::BodyExt::collect(resp.into_body()).await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test]
async fn login_returns_access_and_refresh_token() {
    let abs = spawn_fake_abs_auth().await;
    let (status, json) = post_json(&abs, "/api/abs/login", serde_json::json!({"username":"alice","password":"right"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["user"]["accessToken"], "access-1");
    assert_eq!(json["user"]["refreshToken"], "refresh-1");
}

#[tokio::test]
async fn login_is_only_401_when_abs_rejects_the_credentials() {
    let abs = spawn_fake_abs_auth().await;
    for (password, expected) in [
        ("wrong", StatusCode::UNAUTHORIZED),
        ("too-often", StatusCode::TOO_MANY_REQUESTS),
        ("old-abs", StatusCode::BAD_GATEWAY),
    ] {
        let (status, _) = post_json(&abs, "/api/abs/login", serde_json::json!({"username":"alice","password":password})).await;
        assert_eq!(status, expected, "{password}");
    }
}

#[tokio::test]
async fn refresh_rotates_tokens() {
    let abs = spawn_fake_abs_auth().await;
    let (status, json) = post_json(&abs, "/api/abs/refresh", serde_json::json!({"refresh_token":"refresh-1"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["user"]["accessToken"], "access-2");
    assert_eq!(json["user"]["refreshToken"], "refresh-2");
}

/// The client signs the user out on 401, so an unreachable ABS must answer differently
#[tokio::test]
async fn refresh_tells_a_dead_session_from_a_dead_abs() {
    let abs = spawn_fake_abs_auth().await;
    let body = serde_json::json!({"refresh_token":"expired"});
    assert_eq!(post_json(&abs, "/api/abs/refresh", body.clone()).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(post_json("http://127.0.0.1:1", "/api/abs/refresh", body).await.0, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn logout_ends_the_abs_session() {
    let abs = spawn_fake_abs_auth().await;
    let (status, _) = post_json(&abs, "/api/abs/logout", serde_json::json!({"refresh_token":"refresh-1"})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

// --- WebSocket tests ---

const ITEM: &str = "09c4e9ef-c12a-432c-b92f-88cc47add86a";
const LIBRARY: &str = "7f6a2b1c-3d4e-4f50-8a9b-0c1d2e3f4a5b";
/// The fake ABS answers 403 for this one, like ABS does for a library the user can't access
const FORBIDDEN_ITEM: &str = "00000000-0000-4000-8000-000000000403";
/// ...and returns an absurdly long title for this one
const LONG_TITLE_ITEM: &str = "00000000-0000-4000-8000-000000000999";

/// Fake ABS for the WebSocket tests: `GET /api/items/:id?expanded=1` the way ABS shapes it
async fn spawn_fake_abs_items() -> String {
    use axum::{extract::Path, http::StatusCode, response::IntoResponse, routing::get, Json};
    let app = axum::Router::new().route("/api/items/:id", get(|Path(id): Path<String>| async move {
        let title = match id.as_str() {
            FORBIDDEN_ITEM => return StatusCode::FORBIDDEN.into_response(),
            LONG_TITLE_ITEM => "ä".repeat(5000),
            _ => "Test Book".into(),
        };
        let author = if id == LONG_TITLE_ITEM { "x".repeat(5000) } else { "Test Author".into() };
        Json(serde_json::json!({
            "id": id, "libraryId": LIBRARY, "mediaType": "book",
            "media": { "metadata": { "title": title, "authorName": author }, "chapters": [] },
            "userMediaProgress": { "currentTime": 512.25, "isFinished": false }
        })).into_response()
    }))
    // Token "tok-<name>" belongs to user <name>; anything else is rejected like ABS does
    .route("/api/me", get(|headers: axum::http::HeaderMap| async move {
        let token = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
        match token.strip_prefix("Bearer tok-") {
            Some(name) => Json(serde_json::json!({ "id": format!("id-{name}"), "username": name })).into_response(),
            None => StatusCode::UNAUTHORIZED.into_response(),
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn spawn_test_server() -> std::net::SocketAddr {
    spawn_server(true).await
}

/// With real token validation against the fake ABS `/api/me` (no BYPASS_AUTH)
async fn spawn_test_server_with_auth() -> std::net::SocketAddr {
    spawn_server(false).await
}

async fn spawn_server(bypass_auth: bool) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut cfg = test_config();
    cfg.abs_base_url = spawn_fake_abs_items().await;
    cfg.bypass_auth = bypass_auth;
    let app = build_app(cfg);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

#[tokio::test]
async fn websocket_ping_pong() {
    let addr = spawn_test_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("WS connect failed");

    ws.send(Message::Text(r#"{"type":"ping","sent_at":99999}"#.into()))
        .await
        .unwrap();

    let msg = ws.next().await.unwrap().unwrap();
    let text = msg.into_text().unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["type"], "pong");
    assert_eq!(json["sent_at"], 99999);
}

#[tokio::test]
async fn websocket_invalid_message_returns_error() {
    let addr = spawn_test_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();

    ws.send(Message::Text(r#"{"type":"not_a_real_type"}"#.into()))
        .await
        .unwrap();

    let msg = ws.next().await.unwrap().unwrap();
    let json: serde_json::Value = serde_json::from_str(&msg.into_text().unwrap()).unwrap();
    assert_eq!(json["type"], "error");
}

#[tokio::test]
async fn websocket_create_and_join_room() {
    let addr = spawn_test_server().await;

    // Host creates a room
    let (mut host_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();

    host_ws
        .send(Message::Text(
            serde_json::json!({
                "type": "create_room",
                "room_id": "abcd1234",
                "abs_token": "alice",
                "item_id": ITEM
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();

    let state_msg = host_ws.next().await.unwrap().unwrap();
    let state: serde_json::Value = serde_json::from_str(&state_msg.into_text().unwrap()).unwrap();
    assert_eq!(state["type"], "room_state");
    let room_id = state["room_id"].as_str().unwrap().to_string();
    assert_eq!(room_id, "abcd1234");
    assert_eq!(state["item"]["title"], "Test Book");

    // Guest joins the room
    let (mut guest_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();

    guest_ws
        .send(Message::Text(
            serde_json::json!({
                "type": "join",
                "room_id": room_id,
                "abs_token": "bob"
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();

    // Guest receives room_state
    let guest_msg = guest_ws.next().await.unwrap().unwrap();
    let guest_state: serde_json::Value =
        serde_json::from_str(&guest_msg.into_text().unwrap()).unwrap();
    assert_eq!(guest_state["type"], "room_state");

    // Host receives participant_joined notification
    let host_notif = host_ws.next().await.unwrap().unwrap();
    let notif: serde_json::Value =
        serde_json::from_str(&host_notif.into_text().unwrap()).unwrap();
    assert_eq!(notif["type"], "participant_joined");
    assert_eq!(notif["name"], "bob");
}

#[tokio::test]
async fn websocket_play_intent_and_ready_triggers_play() {
    let addr = spawn_test_server().await;

    let (mut host_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    host_ws
        .send(Message::Text(
            serde_json::json!({"type":"create_room","room_id":"abcd1234","abs_token":"alice","item_id":ITEM})
            .to_string().into(),
        ))
        .await
        .unwrap();
    let state: serde_json::Value =
        serde_json::from_str(&host_ws.next().await.unwrap().unwrap().into_text().unwrap()).unwrap();
    let room_id = state["room_id"].as_str().unwrap().to_string();

    let (mut guest_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    guest_ws
        .send(Message::Text(
            serde_json::json!({"type":"join","room_id":room_id,"abs_token":"bob"})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let _ = guest_ws.next().await; // drain room_state
    let _ = host_ws.next().await; // drain participant_joined

    // Host sends play_intent
    host_ws
        .send(Message::Text(
            serde_json::json!({"type":"play_intent","position":75.5}).to_string().into(),
        ))
        .await
        .unwrap();

    // Both host and guest receive play_intent
    let host_intent: serde_json::Value =
        serde_json::from_str(&host_ws.next().await.unwrap().unwrap().into_text().unwrap()).unwrap();
    assert_eq!(host_intent["type"], "play_intent");
    let guest_intent: serde_json::Value =
        serde_json::from_str(&guest_ws.next().await.unwrap().unwrap().into_text().unwrap()).unwrap();
    assert_eq!(guest_intent["type"], "play_intent");
    assert!((guest_intent["position"].as_f64().unwrap() - 75.5).abs() < f64::EPSILON);

    // Both send ready
    host_ws
        .send(Message::Text(serde_json::json!({"type":"ready"}).to_string().into()))
        .await
        .unwrap();
    guest_ws
        .send(Message::Text(serde_json::json!({"type":"ready"}).to_string().into()))
        .await
        .unwrap();

    // Both should receive play
    let host_play: serde_json::Value =
        serde_json::from_str(&host_ws.next().await.unwrap().unwrap().into_text().unwrap()).unwrap();
    assert_eq!(host_play["type"], "play");
    let guest_play: serde_json::Value =
        serde_json::from_str(&guest_ws.next().await.unwrap().unwrap().into_text().unwrap()).unwrap();
    assert_eq!(guest_play["type"], "play");
    assert!((guest_play["position"].as_f64().unwrap() - 75.5).abs() < f64::EPSILON);
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn send_json(ws: &mut Ws, value: serde_json::Value) {
    ws.send(Message::Text(value.to_string().into())).await.unwrap();
}

async fn recv_json(ws: &mut Ws) -> serde_json::Value {
    serde_json::from_str(&ws.next().await.unwrap().unwrap().into_text().unwrap()).unwrap()
}

/// A room's item_id ends up in every guest's proxied ABS calls (with the guest's token),
/// so a crafted one must never make it into a room — e.g. via a `?host=true&itemId=…` link.
#[tokio::test]
async fn websocket_create_room_rejects_crafted_item_ids() {
    let addr = spawn_test_server().await;
    for bad in ["..%2Fbackups%2F09c4e9ef-c12a-432c-b92f-88cc47add86a%2Fapply", "../users", "item1"] {
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
        send_json(&mut ws, serde_json::json!({
            "type":"create_room","room_id":"abcd1234","abs_token":"alice","item_id":bad
        })).await;
        assert_eq!(recv_json(&mut ws).await["type"], "error", "{bad}");
    }
    // ...and none of them created the room
    let (mut guest, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    send_json(&mut guest, serde_json::json!({"type":"join","room_id":"abcd1234","abs_token":"bob"})).await;
    assert_eq!(recv_json(&mut guest).await["type"], "book_needed");
}

#[tokio::test]
async fn websocket_room_item_details_come_from_abs_not_the_client() {
    let addr = spawn_test_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    // An old/forged client still sending its own details: ignored
    send_json(&mut ws, serde_json::json!({
        "type":"create_room","room_id":"abcd1234","abs_token":"alice","item_id":ITEM,
        "item_title":"Totally Different Book","item_author":"Someone","library_id":"00000000-0000-4000-8000-000000000000"
    })).await;
    let state = recv_json(&mut ws).await;
    assert_eq!(state["item"]["id"], ITEM);
    assert_eq!(state["item"]["title"], "Test Book");
    assert_eq!(state["item"]["author"], "Test Author");
    assert_eq!(state["item"]["library_id"], LIBRARY);
    // ...and so does the start position: the host's ABS progress
    assert_eq!(state["position"], 512.25);
}

/// Names shown in a room are the ABS usernames behind the tokens — never client-supplied
#[tokio::test]
async fn websocket_participant_names_come_from_abs() {
    let addr = spawn_test_server_with_auth().await;
    let (mut host, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    // Extra name fields a forged client might try: ignored
    send_json(&mut host, serde_json::json!({
        "type":"create_room","room_id":"abcd1234","abs_token":"tok-alice","item_id":ITEM,
        "name":"Mallory","username":"Mallory","abs_username":"Mallory"
    })).await;
    let state = recv_json(&mut host).await;
    assert_eq!(state["participants"], serde_json::json!([{"name":"alice","is_host":true}]));

    let (mut guest, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    send_json(&mut guest, serde_json::json!({
        "type":"join","room_id":"abcd1234","abs_token":"tok-bob","name":"alice"
    })).await;
    let state = recv_json(&mut guest).await;
    assert_eq!(state["participants"], serde_json::json!([{"name":"alice","is_host":true},{"name":"bob","is_host":false}]));
    let joined = recv_json(&mut host).await;
    assert_eq!(joined, serde_json::json!({"type":"participant_joined","name":"bob"}));
}

#[tokio::test]
async fn websocket_rejects_token_abs_does_not_accept() {
    let addr = spawn_test_server_with_auth().await;
    for msg in [
        serde_json::json!({"type":"create_room","room_id":"abcd1234","abs_token":"forged","item_id":ITEM}),
        serde_json::json!({"type":"join","room_id":"abcd1234","abs_token":"forged"}),
    ] {
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
        send_json(&mut ws, msg).await;
        let reply = recv_json(&mut ws).await;
        assert_eq!(reply["type"], "error");
        assert_eq!(reply["message"], "ABS token validation failed");
    }
}

#[tokio::test]
async fn websocket_link_opens_the_room_or_joins_it_whatever_it_plays() {
    let addr = spawn_test_server().await;
    let connect = || async { tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap().0 };
    let open = |who: &str, code: &str, item: &str| {
        serde_json::json!({"type":"create_room","room_id":code,"abs_token":who,"item_id":item})
    };
    let mut alice = connect().await;
    send_json(&mut alice, open("alice", "Friday-Books", ITEM)).await;
    assert_eq!(recv_json(&mut alice).await["room_id"], "friday-books");

    // The same link, but with a book Bob can't even access
    let mut bob = connect().await;
    send_json(&mut bob, open("bob", "friday-books", FORBIDDEN_ITEM)).await;
    let state = recv_json(&mut bob).await;
    assert_eq!((&state["type"], &state["item"]["id"]), (&"room_state".into(), &ITEM.into()));

    // Bob switches the book for everyone; one he can't access only gets him a message
    recv_json(&mut alice).await; // participant_joined
    send_json(&mut bob, serde_json::json!({"type":"change_item","abs_token":"bob","item_id":FORBIDDEN_ITEM})).await;
    assert_eq!(recv_json(&mut bob).await["type"], "book_needed");
    send_json(&mut bob, serde_json::json!({"type":"change_item","abs_token":"bob","item_id":LONG_TITLE_ITEM})).await;
    for ws in [&mut alice, &mut bob] {
        let msg = recv_json(ws).await;
        assert_eq!(msg["type"], "item_changed");
        assert_eq!(msg["item"]["id"], LONG_TITLE_ITEM);
        assert_eq!((&msg["position"], &msg["sender_name"]), (&512.25.into(), &"bob".into()));
    }
}

#[tokio::test]
async fn websocket_create_room_fails_for_item_host_cannot_access() {
    let addr = spawn_test_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    send_json(&mut ws, serde_json::json!({
        "type":"create_room","room_id":"abcd1234","abs_token":"alice","item_id":FORBIDDEN_ITEM
    })).await;
    let msg = recv_json(&mut ws).await;
    assert_eq!(msg["type"], "book_needed");
    assert!(msg["message"].as_str().unwrap().contains("Could not load this book"));
}

#[tokio::test]
async fn websocket_clips_long_title_and_author() {
    let addr = spawn_test_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    send_json(&mut ws, serde_json::json!({
        "type":"create_room","room_id":"abcd1234","abs_token":"alice","item_id":LONG_TITLE_ITEM
    })).await;
    let state = recv_json(&mut ws).await;
    assert_eq!(state["item"]["title"].as_str().unwrap().chars().count(), 300);
    assert_eq!(state["item"]["author"].as_str().unwrap().chars().count(), 300);
}

#[tokio::test]
async fn websocket_drops_oversized_messages() {
    let addr = spawn_test_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    let huge = format!(r#"{{"type":"ping","sent_at":0,"pad":"{}"}}"#, "x".repeat(100 * 1024));
    let _ = ws.send(Message::Text(huge.into())).await;
    // The server closes the connection instead of answering
    match ws.next().await {
        None | Some(Err(_)) | Some(Ok(Message::Close(_))) => {}
        Some(Ok(other)) => panic!("expected the connection to close, got {other:?}"),
    }
}

#[tokio::test]
async fn websocket_room_settings_lifecycle() {
    let addr = spawn_test_server().await;

    // Host creates a host-only room
    let (mut host_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    send_json(&mut host_ws, serde_json::json!({
        "type":"create_room","room_id":"abcd1234","abs_token":"alice","item_id":ITEM,
        "settings":{"host_only_controls":true,"pause_on_join_leave":false}
    })).await;
    let state = recv_json(&mut host_ws).await;
    assert_eq!(state["settings"]["host_only_controls"], true);
    assert_eq!(state["settings"]["pause_on_join_leave"], false);

    // Guest joins and sees the settings
    let (mut guest_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    send_json(&mut guest_ws, serde_json::json!({"type":"join","room_id":"abcd1234","abs_token":"bob"})).await;
    let guest_state = recv_json(&mut guest_ws).await;
    assert_eq!(guest_state["settings"]["host_only_controls"], true);
    let _ = recv_json(&mut host_ws).await; // participant_joined

    // Guest seek is denied
    send_json(&mut guest_ws, serde_json::json!({"type":"seek","position":99.0})).await;
    let denied = recv_json(&mut guest_ws).await;
    assert_eq!(denied["type"], "control_denied");
    assert_eq!(denied["playing"], false);

    // Guest cannot change settings: next thing the guest sees is the host's change, not their own
    send_json(&mut guest_ws, serde_json::json!({"type":"update_settings","settings":{"host_only_controls":false,"pause_on_join_leave":true}})).await;
    send_json(&mut host_ws, serde_json::json!({"type":"update_settings","settings":{"host_only_controls":false,"pause_on_join_leave":false}})).await;
    for ws in [&mut host_ws, &mut guest_ws] {
        let changed = recv_json(ws).await;
        assert_eq!(changed["type"], "settings_changed");
        assert_eq!(changed["settings"]["host_only_controls"], false);
        assert_eq!(changed["settings"]["pause_on_join_leave"], false);
    }

    // Guest may now seek; host receives it
    send_json(&mut guest_ws, serde_json::json!({"type":"seek","position":42.0})).await;
    let seek = recv_json(&mut host_ws).await;
    assert_eq!(seek["type"], "seek");
    assert_eq!(seek["position"], 42.0);
}

// --- ABS proxy: covers ---

/// Fake ABS that serves a cover and echoes whether it received an Authorization header.
async fn spawn_fake_abs() -> String {
    use axum::{http::HeaderMap, response::IntoResponse, routing::get, Router};
    let app = Router::new()
        .route("/api/items/:id/cover", get(|headers: HeaderMap| async move {
            let auth = if headers.contains_key("authorization") { "auth" } else { "noauth" };
            ([("content-type", "image/jpeg")], format!("cover-bytes-{auth}")).into_response()
        }))
        .route("/api/items/:id", get(|| async { "item" }))
        .route("/api/libraries/:id/search", get(|headers: HeaderMap, uri: axum::http::Uri| async move {
            let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("none").to_string();
            format!("{} {}", uri, auth)
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn proxy_get(abs_url: &str, path: &str, token: Option<&str>) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    proxy_request(abs_url, "GET", path, token).await
}

async fn proxy_request(abs_url: &str, method: &str, path: &str, token: Option<&str>) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut cfg = test_config();
    cfg.abs_base_url = abs_url.into();
    let mut req = Request::builder().method(method).uri(format!("/api/abs-proxy/{path}"));
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let resp = build_app(cfg).oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = http_body_util::BodyExt::collect(resp.into_body()).await.unwrap().to_bytes().to_vec();
    (status, headers, body)
}

#[tokio::test]
async fn proxy_serves_cover_without_token() {
    let abs = spawn_fake_abs().await;
    let (status, headers, body) = proxy_get(&abs, "api/items/09c4e9ef-c12a-432c-b92f-88cc47add86a/cover", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    assert!(headers["cache-control"].to_str().unwrap().contains("max-age"));
    assert_eq!(body, b"cover-bytes-noauth");
}

#[tokio::test]
async fn proxy_never_forwards_token_for_covers() {
    let abs = spawn_fake_abs().await;
    let (status, _, body) = proxy_get(&abs, "api/items/abc/cover", Some("secret")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"cover-bytes-noauth");
}

#[tokio::test]
async fn proxy_still_requires_token_for_other_item_paths() {
    let abs = spawn_fake_abs().await;
    let (status, _, _) = proxy_get(&abs, "api/items/abc", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn proxy_forwards_path_query_and_token() {
    let abs = spawn_fake_abs().await;
    let (status, _, body) = proxy_get(&abs, "api/libraries/lib1/search?q=fox&limit=40", Some("tok")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(String::from_utf8(body).unwrap(), "/api/libraries/lib1/search?q=fox&limit=40 Bearer tok");
}

#[tokio::test]
async fn proxy_forwards_only_playlists_and_segments_of_hls_streams() {
    let (abs, hits) = spawn_counting_abs().await;
    let id = "09c4e9ef-c12a-432c-b92f-88cc47add86a";
    for file in ["output.m3u8", "output-12.ts"] {
        let (status, _, _) = proxy_get(&abs, &format!("hls/{id}/{file}"), None).await;
        assert_eq!(status, StatusCode::OK, "{file}");
    }
    for path in [
        format!("hls/{id}/files.txt"),
        format!("hls/{id}/output"),
        format!("hls/{id}/a.b.ts"),
        format!("hls/{id}/%2e%2e"),
        "hls/../output.ts".into(),
        "hls/%2e%2e/output.ts".into(),
        format!("hls/{id}/x%2foutput.ts"),
    ] {
        let (status, _, _) = proxy_get(&abs, &path, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn proxy_blocks_paths_not_in_route_table() {
    let abs = spawn_fake_abs().await;
    for path in [
        "api/items/abc/file/1",          // raw audio download — was allowed by the old prefix match
        "api/items/abc/ebook",
        "api/libraries/a/b/c/items",     // was allowed by the old prefix/suffix match
        "api/items/abc/cover/extra",
        "api/users",
        "login",
    ] {
        let (status, _, _) = proxy_get(&abs, path, Some("tok")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
}

/// Fake ABS that accepts anything and counts what reaches it.
async fn spawn_counting_abs() -> (String, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let app = axum::Router::new().fallback(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        async { "forwarded" }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), hits)
}

/// Sensitive endpoints taken from the ABS source (server/routers/ApiRouter.js, Auth.js,
/// Server.js, routers/PublicRouter.js). None may reach ABS, even with a valid token —
/// a guest's token is still a full ABS session, maybe an admin's.
#[tokio::test]
async fn proxy_never_forwards_admin_destructive_or_auth_endpoints() {
    let (abs, hits) = spawn_counting_abs().await;
    let id = "09c4e9ef-c12a-432c-b92f-88cc47add86a";
    let cases: &[(&str, String)] = &[
        // Login / session / account
        ("POST", "login".into()),
        ("POST", "logout".into()),
        ("POST", "auth/refresh".into()),
        ("GET", "auth/openid".into()),
        ("GET", "auth/openid/config".into()),
        ("POST", "init".into()),
        ("GET", "status".into()),
        ("PATCH", "api/me/password".into()),
        ("POST", "api/authorize".into()),
        ("GET", "api/api-keys".into()),
        ("POST", "api/api-keys".into()),
        ("DELETE", format!("api/api-keys/{id}")),
        ("GET", "api/me/sessions".into()),
        ("DELETE", format!("api/me/sessions/{id}")),
        // User administration
        ("GET", "api/users".into()),
        ("GET", "api/users/online".into()),
        ("POST", "api/users".into()),
        ("GET", format!("api/users/{id}")),
        ("PATCH", format!("api/users/{id}")),
        ("DELETE", format!("api/users/{id}")),
        ("PATCH", format!("api/users/{id}/openid-unlink")),
        // Server administration
        ("PATCH", "api/settings".into()),
        ("GET", "api/auth-settings".into()),
        ("PATCH", "api/auth-settings".into()),
        ("GET", "api/backups".into()),
        ("POST", "api/backups".into()),
        ("GET", format!("api/backups/{id}/apply")),   // a GET that restores a backup
        ("GET", format!("api/backups/{id}/download")),
        ("DELETE", format!("api/backups/{id}")),
        ("PATCH", "api/backups/path".into()),
        ("GET", "api/filesystem".into()),
        ("POST", "api/filesystem/pathexists".into()),
        ("GET", "api/logger-data".into()),
        ("GET", "api/sessions".into()),
        ("POST", "api/sessions/batch/delete".into()),
        ("DELETE", format!("api/sessions/{id}")),
        ("POST", "api/notifications".into()),
        ("GET", "api/notifications/test".into()),
        ("PATCH", "api/emails/settings".into()),
        ("POST", "api/custom-metadata-providers".into()),
        ("POST", "api/cache/purge".into()),
        ("POST", "api/watcher/update".into()),
        ("POST", "api/validate-cron".into()),
        ("GET", "api/stats/server".into()),
        // Libraries
        ("POST", "api/libraries".into()),
        ("PATCH", format!("api/libraries/{id}")),
        ("DELETE", format!("api/libraries/{id}")),
        ("DELETE", format!("api/libraries/{id}/issues")),
        ("POST", format!("api/libraries/{id}/scan")),
        ("POST", format!("api/libraries/{id}/remove-metadata")),
        ("GET", format!("api/libraries/{id}/matchall")),  // GET that rewrites metadata
        ("GET", format!("api/libraries/{id}/download")),
        ("POST", "api/libraries/order".into()),
        // Media items
        ("DELETE", format!("api/items/{id}")),
        ("PATCH", format!("api/items/{id}/media")),
        ("POST", format!("api/items/{id}/cover")),
        ("PATCH", format!("api/items/{id}/cover")),
        ("DELETE", format!("api/items/{id}/cover")),
        ("POST", format!("api/items/{id}/match")),
        ("PATCH", format!("api/items/{id}/tracks")),
        ("POST", format!("api/items/{id}/scan")),
        ("POST", format!("api/items/{id}/chapters")),
        ("GET", format!("api/items/{id}/download")),
        ("GET", format!("api/items/{id}/file/123")),
        ("DELETE", format!("api/items/{id}/file/123")),
        ("POST", "api/items/batch/delete".into()),
        ("POST", "api/items/batch/update".into()),
        ("POST", "api/items/batch/scan".into()),
        ("POST", "api/upload".into()),
        ("POST", format!("api/tools/item/{id}/encode-m4b")),
        ("POST", format!("api/tools/item/{id}/embed-metadata")),
        ("POST", "api/tools/batch/embed-metadata".into()),
        ("DELETE", format!("api/authors/{id}")),
        ("PATCH", format!("api/series/{id}")),
        ("DELETE", "api/tags/sometag".into()),
        ("DELETE", "api/genres/somegenre".into()),
        ("POST", format!("api/podcasts/{id}/download-episodes")),
        ("GET", format!("api/podcasts/{id}/clear-queue")),   // GET that mutates
        ("DELETE", format!("api/podcasts/{id}/episode/{id}")),
        // Sharing / feeds (make media public)
        ("POST", "api/share/mediaitem".into()),
        ("POST", format!("api/feeds/item/{id}/open")),
        ("PATCH", "public/share/slug/progress".into()),
        // The user's own data, beyond what the party needs
        ("PATCH", format!("api/me/progress/{id}")),
        ("DELETE", format!("api/me/progress/{id}")),
        ("PATCH", "api/me/progress/batch/update".into()),
        ("GET", format!("api/me/series/{id}/remove-from-continue-listening")),  // GET that mutates
        ("PATCH", format!("api/me/item/{id}/bookmark")),
        ("DELETE", format!("api/me/item/{id}/bookmark/123")),
        ("POST", "api/session/local".into()),
        ("POST", "api/session/local-all".into()),
        ("DELETE", format!("api/collections/{id}")),
        ("DELETE", format!("api/playlists/{id}")),
    ];
    for (method, path) in cases {
        let (status, _, _) = proxy_request(&abs, method, path, Some("tok")).await;
        assert!(
            status == StatusCode::FORBIDDEN || status == StatusCode::METHOD_NOT_ALLOWED,
            "{method} {path} -> {status}"
        );
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0, "a blocked request reached ABS");

    // Control: the counting fake does see an allowed request
    let (status, _, _) = proxy_request(&abs, "GET", &format!("api/items/{id}"), Some("tok")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

/// Changes something although it's a GET, so a mere link must not be able to trigger it
#[tokio::test]
async fn removing_from_continue_listening_needs_a_token() {
    let (abs, hits) = spawn_counting_abs().await;
    let path = "api/me/progress/09c4e9ef-c12a-432c-b92f-88cc47add86a/remove-from-continue-listening";

    let (status, _, _) = proxy_request(&abs, "GET", path, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    let (status, _, _) = proxy_request(&abs, "GET", path, Some("tok")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn proxy_blocks_traversal_and_odd_segments() {
    let abs = spawn_fake_abs().await;
    for path in [
        "api/items/../cover",            // :item_id would capture ".."
        "api/items/..",
        "api/items/%2e%2e/cover",
        "api/items/a%2Fb/cover",
        "api/items/./cover",
        "api/items//cover",
        "api/me/",
    ] {
        let (status, _, _) = proxy_get(&abs, path, Some("tok")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn proxy_rejects_wrong_method_on_listed_paths() {
    let abs = spawn_fake_abs().await;
    for (method, path) in [
        ("POST", "api/items/abc/cover"),
        ("DELETE", "api/items/abc"),
        ("PATCH", "api/me"),
        ("GET", "api/items/abc/play"),
        ("PUT", "api/session/s1/sync"),
    ] {
        let (status, _, _) = proxy_request(&abs, method, path, Some("tok")).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{method} {path}");
    }
}

// --- MP3s with an exact time index ---

/// ABS as far as `/public/session/:id/track/:index` goes: track 1 is an MP3, track 2 isn't
async fn spawn_fake_abs_audio() -> (String, Vec<u8>) {
    // 10 frames of 128 and 64 kbit/s, 44.1 kHz
    let mp3: Vec<u8> = (0..10)
        .flat_map(|i| {
            let (rate, len) = if i % 2 == 0 { (0x90, 417) } else { (0x50, 208) };
            let mut frame = vec![i as u8; len];
            frame[..4].copy_from_slice(&[0xff, 0xfb, rate, 0xc0]);
            frame
        })
        .collect();
    let file = mp3.clone();
    let track = move |axum::extract::Path((_, index)): axum::extract::Path<(String, u32)>, headers: axum::http::HeaderMap| {
        let data = if index == 1 { file.clone() } else { vec![0; 3000] };
        let range = headers.get("range").map(|r| r.to_str().unwrap().to_string());
        async move {
            let etag = format!("\"file{index}\"");
            match range {
                None => (StatusCode::OK, [("etag", etag), ("x", String::new())], data),
                Some(r) => {
                    let (a, b) = r.strip_prefix("bytes=").unwrap().split_once('-').unwrap();
                    let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
                    let b = b.min(data.len() - 1);
                    let range = format!("bytes {a}-{b}/{}", data.len());
                    (StatusCode::PARTIAL_CONTENT, [("etag", etag), ("content-range", range)], data[a..=b].to_vec())
                }
            }
        }
    };
    let app = axum::Router::new().route("/public/session/:id/track/:index", axum::routing::get(track));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, mp3)
}

#[tokio::test]
async fn vbr_mp3_is_served_as_header_plus_original_file() {
    let (abs, mp3) = spawn_fake_abs_audio().await;
    let app = build_app(Config { abs_base_url: abs, ..test_config() });
    let get = |path: String, range: Option<String>| {
        let mut req = Request::builder().uri(path);
        if let Some(r) = range {
            req = req.header("range", r);
        }
        let app = app.clone();
        async move {
            let resp = app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
            let (parts, body) = resp.into_parts();
            let body = http_body_util::BodyExt::collect(body).await.unwrap().to_bytes().to_vec();
            (parts.status, parts.headers, body)
        }
    };
    let id = |n: u32| format!("/api/audio/00000000-0000-4000-8000-00000000000{n}");

    let (status, _, body) = get(format!("{}/1/prepare", id(1)), None).await;
    assert_eq!((status, &body[..]), (StatusCode::OK, &br#"{"checked":true,"exact":true,"timeline":[]}"#[..]));
    // Another listener's session, not prepared
    let (_, headers, whole) = get(format!("{}/1/track.m4a", id(2)), None).await;
    assert_eq!(headers["content-type"], "audio/mp4");
    assert!(whole.ends_with(&mp3) && whole[4..8] == *b"ftyp");
    let head = whole.len() - mp3.len();

    let last = whole.len() - 1;
    for (range, start, end) in [
        ("bytes=0-".to_string(), 0, last),
        ("bytes=5-20".into(), 5, 20),
        (format!("bytes={}-{}", head - 3, head + 700), head - 3, head + 700),
        (format!("bytes={}-", head + 1000), head + 1000, last),
        ("bytes=-10".into(), last - 9, last),
    ] {
        let (status, headers, body) = get(format!("{}/1/track.m4a", id(1)), Some(range.clone())).await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT, "{range}");
        assert_eq!(headers["content-range"], format!("bytes {start}-{end}/{}", whole.len()));
        assert!(body == whole[start..=end], "{range}");
    }
    let (status, ..) = get(format!("{}/1/track.m4a", id(1)), Some(format!("bytes={}-", whole.len()))).await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);

    // Not an MP3: the client is told to play it straight from ABS
    let (_, _, body) = get(format!("{}/2/prepare", id(1)), None).await;
    assert_eq!(body, br#"{"checked":false,"exact":false,"timeline":[]}"#);

    let (_, _, body) = get(format!("{}/2/quiet?from=0&to=60", id(1)), None).await;
    assert_eq!(body, br#"{"at":null}"#);
    for span in ["from=0&to=9999", "from=5&to=5", "from=NaN&to=5", "from=1"] {
        let (status, ..) = get(format!("{}/1/quiet?{span}", id(1)), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{span}");
    }
    // Anything but a session ID and a number never reaches ABS
    let (status, ..) = get("/api/audio/..%2fapi/1/prepare".into(), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

//! End-to-end tests that drive the full router against an in-memory database.

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode},
};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use party_games::{AppState, app, db, games::imposter::Timing};
use serde_json::{Value, json};
use tower::ServiceExt;

/// The settings timers (seconds) never run out during a test, but the
/// countdown is short, so voting opens soon after everyone is ready.
async fn test_app() -> Router {
    app_with_timing(Timing {
        second_ms: 1000,
        countdown_ms: 20,
        show_ms: 20,
    })
    .await
}

/// Every timer is short: a settings "second" is 10ms.
async fn fast_app() -> Router {
    app_with_timing(Timing {
        second_ms: 10,
        countdown_ms: 10,
        show_ms: 10,
    })
    .await
}

async fn app_with_timing(timing: Timing) -> Router {
    let pool = db::connect("sqlite::memory:").await.expect("connect db");
    app(AppState::with_timing(pool, timing))
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(json) => {
            request = request.header("content-type", "application/json");
            Body::from(json.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, value)
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Value) {
    call(app, Method::GET, uri, None).await
}

async fn post(app: &Router, uri: &str, body: Value) -> (StatusCode, Value) {
    call(app, Method::POST, uri, Some(body)).await
}

async fn post_empty(app: &Router, uri: &str) -> (StatusCode, Value) {
    call(app, Method::POST, uri, None).await
}

async fn create_game(app: &Router, num_imposters: u32) -> String {
    create_game_with_sets(app, num_imposters, 5).await
}

/// A game with only the raise-your-hand mode, so sets skip choosing. Its
/// last set is the written one.
async fn create_game_with_sets(app: &Router, num_imposters: u32, num_sets: u32) -> String {
    create_game_with(
        app,
        json!({ "game_type": "imposter", "num_imposters": num_imposters, "num_sets": num_sets,
                "modes": ["raise_hand"] }),
    )
    .await
}

async fn create_game_with(app: &Router, body: Value) -> String {
    let (status, game) = post(app, "/api/v1/game", body).await;
    assert_eq!(status, StatusCode::CREATED, "{game}");
    game["id"].as_str().unwrap().to_string()
}

async fn add_player(app: &Router, game_id: &str, name: &str) -> String {
    let (status, player) = post(
        app,
        "/api/v1/player",
        json!({ "game_id": game_id, "name": name }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{player}");
    player["id"].as_str().unwrap().to_string()
}

async fn add_players(app: &Router, game_id: &str, count: usize) -> Vec<String> {
    let mut ids = Vec::new();
    for i in 0..count {
        ids.push(add_player(app, game_id, &format!("player{i}")).await);
    }
    ids
}

fn rounds(game_id: &str) -> String {
    format!("/api/v1/game/{game_id}/imposter/rounds")
}

async fn assignment(app: &Router, game_id: &str, player_id: &str) -> Value {
    let (status, view) = get(
        app,
        &format!("{}/current?player_id={player_id}", rounds(game_id)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    view["assignment"].clone()
}

/// Submit a vote.
async fn vote(app: &Router, game_id: &str, voter: &str, target: &str) -> (StatusCode, Value) {
    post(
        app,
        &format!("{}/current/votes", rounds(game_id)),
        json!({ "voter_id": voter, "target_id": target }),
    )
    .await
}

/// Select someone without submitting.
async fn select(app: &Router, game_id: &str, voter: &str, target: &str) -> (StatusCode, Value) {
    call(
        app,
        Method::PUT,
        &format!("{}/current/selection", rounds(game_id)),
        Some(json!({ "voter_id": voter, "target_id": target })),
    )
    .await
}

async fn ready(app: &Router, game_id: &str, player: &str) -> (StatusCode, Value) {
    post(
        app,
        &format!("{}/current/ready", rounds(game_id)),
        json!({ "player_id": player }),
    )
    .await
}

/// Write an answer in a written round.
async fn answer(app: &Router, game_id: &str, player: &str, text: &str) -> (StatusCode, Value) {
    post(
        app,
        &format!("{}/current/answer", rounds(game_id)),
        json!({ "player_id": player, "text": text }),
    )
    .await
}

async fn current(app: &Router, game_id: &str) -> Value {
    let (status, view) = get(app, &format!("{}/current", rounds(game_id))).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    view
}

async fn reveal(app: &Router, game_id: &str) -> Value {
    let (status, view) = post_empty(app, &format!("{}/current/reveal", rounds(game_id))).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    view
}

/// The current round's imposter, in a one-imposter game.
async fn imposter_of(app: &Router, game_id: &str, players: &[String]) -> String {
    for player in players {
        if assignment(app, game_id, player).await["is_imposter"] == true {
            return player.clone();
        }
    }
    panic!("no imposter");
}

async fn game_status(app: &Router, game_id: &str) -> Value {
    get(app, &format!("/api/v1/game/{game_id}")).await.1["status"].clone()
}

/// Poll the current round until it reaches `phase`.
async fn wait_for_phase(app: &Router, game_id: &str, phase: &str) -> Value {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let (status, view) = get(app, &format!("{}/current", rounds(game_id))).await;
        if status == StatusCode::OK && view["phase"] == phase {
            return view;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "round never reached {phase}: {view}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

/// Everyone reads their question (or writes an answer), then wait out the
/// countdown until voting opens.
async fn start_voting(app: &Router, game_id: &str, players: &[String]) -> Value {
    let written = current(app, game_id).await["mode"] == "written";
    for player in players {
        let (status, view) = if written {
            answer(app, game_id, player, &format!("answer from {player}")).await
        } else {
            ready(app, game_id, player).await
        };
        assert_eq!(status, StatusCode::OK, "{view}");
    }
    wait_for_phase(app, game_id, "voting").await
}

#[tokio::test]
async fn imposter_lobby_caps_players_at_32() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    add_players(&app, &game_id, 31).await;

    let first = post(
        &app,
        "/api/v1/player",
        json!({ "game_id": game_id, "name": "Taylor" }),
    );
    let second = post(
        &app,
        "/api/v1/player",
        json!({ "game_id": game_id, "name": "Jordan" }),
    );
    let (first, second) = tokio::join!(first, second);
    let (joined, rejected) = if first.0 == StatusCode::CREATED {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(joined.0, StatusCode::CREATED, "{}", joined.1);
    assert_eq!(rejected.0, StatusCode::CONFLICT);
    assert_eq!(
        rejected.1["error"],
        "This game is full (32 players maximum)."
    );

    let (status, game) = get(&app, &format!("/api/v1/game/{game_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(game["max_players"], 32);
    assert_eq!(game["players"].as_array().unwrap().len(), 32);

    let (status, round) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CREATED, "{round}");
    assert_eq!(round["total_players"], 32);
}

#[tokio::test]
async fn full_round_flow() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let players = add_players(&app, &game_id, 4).await;

    let (status, game) = get(&app, &format!("/api/v1/game/{game_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(game["status"], "lobby");
    assert_eq!(game["settings"]["num_imposters"], 1);
    assert_eq!(game["settings"]["num_sets"], 5);
    assert_eq!(game["settings"]["write_seconds"], 60, "default");
    assert_eq!(game["settings"]["read_seconds"], 20, "default");
    assert_eq!(game["players"].as_array().unwrap().len(), 4);

    let (status, round) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CREATED, "{round}");
    assert_eq!(round["round_number"], 1);
    assert_eq!(round["set_number"], 1);
    assert_eq!(round["round_in_set"], 1);
    assert_eq!(round["phase"], "answering");
    assert!(
        round["assignment"].is_null(),
        "public view must not leak assignments"
    );
    assert!(
        round["prompt"].is_null(),
        "the prompt is secret until voting"
    );

    let (_, game) = get(&app, &format!("/api/v1/game/{game_id}")).await;
    assert_eq!(game["status"], "in_progress");

    // Exactly one imposter; everyone else shares one prompt.
    let mut imposter = None;
    let mut prompts = Vec::new();
    for player in &players {
        let a = assignment(&app, &game_id, player).await;
        if a["is_imposter"] == true {
            assert!(a["prompt"].is_null());
            assert!(
                imposter.replace(player.clone()).is_none(),
                "more than one imposter"
            );
        } else {
            prompts.push(a["prompt"].as_str().unwrap().to_string());
        }
    }
    let imposter = imposter.expect("no imposter chosen");
    assert_eq!(prompts.len(), 3);
    assert!(prompts.iter().all(|p| p == &prompts[0]));

    // Reading ends once everyone is ready: the countdown starts.
    for (i, player) in players.iter().enumerate() {
        let (status, view) = ready(&app, &game_id, player).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["ready_ids"].as_array().unwrap().len(), i + 1);
        if i < players.len() - 1 {
            assert!(view["answer_at"].is_null());
        } else {
            assert_eq!(view["phase"], "answering");
            let answer_at = view["answer_at"].as_i64().expect("countdown started");
            assert_eq!(view["deadline"].as_i64().unwrap(), answer_at + 20);
        }
    }
    let view = wait_for_phase(&app, &game_id, "voting").await;
    assert!(view["deadline"].as_i64().is_some());
    assert_eq!(
        view["prompt"],
        prompts[0].as_str(),
        "voting shows the prompt"
    );
    assert_eq!(view["answers"], json!([]));

    // Everyone accuses the imposter; the imposter accuses someone else.
    let scapegoat = players.iter().find(|p| **p != imposter).unwrap();
    for (i, player) in players.iter().enumerate() {
        let target = if *player == imposter {
            scapegoat
        } else {
            &imposter
        };
        let (status, view) = vote(&app, &game_id, player, target).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["votes_cast"], i as i64 + 1);
        if i < players.len() - 1 {
            assert_eq!(view["phase"], "voting");
            assert!(view["result"].is_null());
        } else {
            assert_eq!(view["phase"], "revealed", "last vote should auto-reveal");
        }
    }

    let (_, view) = get(&app, &format!("{}/current", rounds(&game_id))).await;
    let result = &view["result"];
    assert_eq!(result["voted_out"], imposter.as_str());
    assert_eq!(result["voted_out_was_imposter"], true);
    // Catching the imposter ends the set, so it can be named.
    assert_eq!(result["ends_set"], true);
    assert_eq!(result["imposter_ids"], json!([imposter]));
    assert_eq!(result["prompt"], prompts[0].as_str());
    assert_eq!(result["tally"][0]["votes"], 3);
    assert_eq!(result["votes"].as_array().unwrap().len(), 4);
    // Innocents: +1 for the right vote, +2 for catching the imposter.
    let scores = result["scores"].as_array().unwrap();
    assert_eq!(scores.len(), 4);
    for score in scores {
        let expected = if score["player_id"] == imposter.as_str() {
            0
        } else {
            3
        };
        assert_eq!(score["points"], expected, "{score}");
    }
    assert_eq!(
        scores[3]["player_id"],
        imposter.as_str(),
        "sorted by points"
    );

    // The next round starts the next set.
    let (status, round) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CREATED, "{round}");
    assert_eq!(round["round_number"], 2);
    assert_eq!(round["set_number"], 2);
    assert_eq!(round["round_in_set"], 1);
}

#[tokio::test]
async fn multiple_imposters_need_enough_players() {
    let app = test_app().await;
    let game_id = create_game(&app, 2).await;
    let mut players = add_players(&app, &game_id, 3).await;

    let (status, body) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    players.push(add_player(&app, &game_id, "late").await);
    let (status, _) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CREATED);

    let mut imposters = 0;
    for player in &players {
        if assignment(&app, &game_id, player).await["is_imposter"] == true {
            imposters += 1;
        }
    }
    assert_eq!(imposters, 2);
}

#[tokio::test]
async fn rejects_invalid_game_requests() {
    let app = test_app().await;

    let (status, _) = post(&app, "/api/v1/game", json!({ "game_type": "chess" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _) = post(&app, "/api/v1/game", json!({ "game_type": "imposter" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, body) = post(
        &app,
        "/api/v1/game",
        json!({ "game_type": "imposter", "num_imposters": 0, "num_sets": 3 }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("num_imposters"));

    let (status, game) = post(
        &app,
        "/api/v1/game",
        json!({ "game_type": "imposter", "num_imposters": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{game}");
    assert_eq!(game["settings"]["num_sets"], 4, "default");

    for num_sets in [0, 11] {
        let (status, body) = post(
            &app,
            "/api/v1/game",
            json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": num_sets }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["error"].as_str().unwrap().contains("num_sets"));
    }

    for (field, value) in [
        ("read_seconds", 2),
        ("vote_seconds", 301),
        ("results_seconds", 0),
        ("write_seconds", 0),
    ] {
        let mut body = json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 3 });
        body[field] = json!(value);
        let (status, body) = post(&app, "/api/v1/game", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["error"].as_str().unwrap().contains(field), "{body}");
    }

    let (status, game) = post(
        &app,
        "/api/v1/game",
        json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 3,
                "read_seconds": 10, "vote_seconds": 60, "results_seconds": 5 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(game["settings"]["read_seconds"], 10);
    assert_eq!(game["settings"]["vote_seconds"], 60);
    assert_eq!(game["settings"]["results_seconds"], 5);

    let (status, _) = get(&app, "/api/v1/game/does-not-exist").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn player_validation() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;

    let (status, _) = post(
        &app,
        "/api/v1/player",
        json!({ "game_id": game_id, "name": "  " }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = post(
        &app,
        "/api/v1/player",
        json!({ "game_id": "nope", "name": "Ann" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    add_player(&app, &game_id, "Ann").await;
    let (status, _) = post(
        &app,
        "/api/v1/player",
        json!({ "game_id": game_id, "name": "Ann" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The same name is fine in a different game.
    let other_game = create_game(&app, 1).await;
    add_player(&app, &other_game, "Ann").await;

    add_players(&app, &game_id, 3).await;
    let (status, players) = get(&app, &format!("/api/v1/game/{game_id}/players")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(players.as_array().unwrap().len(), 4);

    post_empty(&app, &rounds(&game_id)).await;
    let (status, _) = post(
        &app,
        "/api/v1/player",
        json!({ "game_id": game_id, "name": "Late" }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "joining after the game started"
    );
}

#[tokio::test]
async fn vote_validation() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let players = add_players(&app, &game_id, 4).await;
    let other_game = create_game(&app, 1).await;
    let outsider = add_player(&app, &other_game, "outsider").await;

    let (status, _) = vote(&app, &game_id, &players[0], &players[1]).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no round yet");

    post_empty(&app, &rounds(&game_id)).await;
    let (status, _) = vote(&app, &game_id, &players[0], &players[1]).await;
    assert_eq!(status, StatusCode::CONFLICT, "still answering");

    let (status, _) = select(&app, &game_id, &players[0], &players[1]).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "cannot select while answering"
    );
    let (status, _) = ready(&app, &game_id, &outsider).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "outsider cannot be ready");

    start_voting(&app, &game_id, &players).await;
    let (status, _) = ready(&app, &game_id, &players[0]).await;
    assert_eq!(status, StatusCode::CONFLICT, "reading is over");

    let (status, _) = vote(&app, &game_id, &players[0], &players[0]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "self vote");
    let (status, _) = vote(&app, &game_id, &players[0], &outsider).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "target from another game");
    let (status, _) = vote(&app, &game_id, &players[0], "nobody").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = select(&app, &game_id, &players[0], &players[0]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "self selection");

    // A selection can change, and isn't a vote until it is submitted.
    let (status, view) = select(&app, &game_id, &players[0], &players[1]).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["votes_cast"], 0);
    assert_eq!(
        view["own_vote"],
        json!({ "target_id": players[1], "submitted": false })
    );
    let (_, view) = select(&app, &game_id, &players[0], &players[2]).await;
    assert_eq!(view["own_vote"]["target_id"], players[2].as_str());

    let (status, view) = vote(&app, &game_id, &players[0], &players[2]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["votes_cast"], 1);
    assert_eq!(
        view["own_vote"],
        json!({ "target_id": players[2], "submitted": true })
    );

    // A submitted vote is final.
    let (status, _) = vote(&app, &game_id, &players[0], &players[1]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = select(&app, &game_id, &players[0], &players[1]).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _) = get(
        &app,
        &format!("{}/current?player_id={outsider}", rounds(&game_id)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "outsider cannot see this game's assignment"
    );
}

#[tokio::test]
async fn forced_reveal_then_next_round() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let players = add_players(&app, &game_id, 4).await;

    post_empty(&app, &rounds(&game_id)).await;
    let (status, _) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CONFLICT, "round 1 still in progress");

    let (status, _) = post_empty(&app, &format!("{}/current/reveal", rounds(&game_id))).await;
    assert_eq!(status, StatusCode::CONFLICT, "cannot reveal before voting");

    let imposter = imposter_of(&app, &game_id, &players).await;
    start_voting(&app, &game_id, &players).await;
    vote(&app, &game_id, &players[0], &players[1]).await;
    // A selection that was never submitted still counts at the reveal.
    select(&app, &game_id, &players[2], &players[3]).await;
    let (status, view) = post_empty(&app, &format!("{}/current/reveal", rounds(&game_id))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["phase"], "revealed");
    assert_eq!(view["votes_cast"], 2);
    assert!(
        view["deadline"].as_i64().is_some(),
        "next round is scheduled"
    );
    let result = &view["result"];
    assert!(result["voted_out"].is_null(), "a tie votes nobody out");
    assert_eq!(result["voted_out_was_imposter"], false);
    // The set goes on, so nothing gives the imposter away.
    assert_eq!(result["ends_set"], false);
    assert_eq!(result["imposter_ids"], json!([]));
    assert!(result["scores"].is_null());
    let first_prompt = view["result"]["prompt"].clone();

    // The next round continues the set, with the same imposter.
    let (status, round) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(round["round_number"], 2);
    assert_eq!(round["set_number"], 1);
    assert_eq!(round["round_in_set"], 2);
    assert_eq!(round["mode"], "raise_hand");
    assert_eq!(imposter_of(&app, &game_id, &players).await, imposter);

    let (status, round1) = get(&app, &format!("{}/1", rounds(&game_id))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(round1["result"]["prompt"], first_prompt);

    let (status, round2) = get(&app, &format!("{}/2", rounds(&game_id))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        round2["result"].is_null(),
        "unrevealed round must not leak its result"
    );

    let mut second_prompt = Value::Null;
    for p in &players {
        let a = assignment(&app, &game_id, p).await;
        if a["is_imposter"] == false {
            second_prompt = a["prompt"].clone();
        }
    }
    assert_ne!(second_prompt, first_prompt, "prompts should not repeat");

    let (status, _) = get(&app, &format!("{}/99", rounds(&game_id))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Start a round and play it through with nobody voting, so the imposter
/// is never caught; returns the revealed view.
async fn play_round(app: &Router, game_id: &str, players: &[String]) -> Value {
    let (status, round) = post_empty(app, &rounds(game_id)).await;
    assert_eq!(status, StatusCode::CREATED, "{round}");
    play_current_round(app, game_id, players).await
}

#[tokio::test]
async fn game_finishes_after_last_set() {
    let app = test_app().await;
    let game_id = create_game_with_sets(&app, 1, 2).await;
    let players = add_players(&app, &game_id, 4).await;

    // Set 1: three rounds with the same imposter, who is never caught.
    let mut imposter = None;
    for round_in_set in 1..=3 {
        let (status, round) = post_empty(&app, &rounds(&game_id)).await;
        assert_eq!(status, StatusCode::CREATED, "{round}");
        assert_eq!(round["set_number"], 1);
        assert_eq!(round["round_in_set"], round_in_set);
        assert_eq!(round["mode"], "raise_hand");
        let this = imposter_of(&app, &game_id, &players).await;
        assert_eq!(imposter.get_or_insert(this.clone()), &this, "same imposter");

        let view = play_current_round(&app, &game_id, &players).await;
        let result = &view["result"];
        assert_eq!(result["ends_set"], round_in_set == 3);
        if round_in_set < 3 {
            assert_eq!(result["imposter_ids"], json!([]));
            assert!(result["scores"].is_null());
        }
    }
    // The uncaught imposter is named at the end of the set, with a point a round.
    let (_, round3) = get(&app, &format!("{}/3", rounds(&game_id))).await;
    let result = &round3["result"];
    let imposter = imposter.unwrap();
    assert_eq!(result["imposter_ids"], json!([imposter]));
    assert_eq!(result["scores"][0]["player_id"], imposter.as_str());
    assert_eq!(result["scores"][0]["points"], 3);
    assert_eq!(result["scores"][1]["points"], 0);
    assert_eq!(game_status(&app, &game_id).await, "in_progress");

    // Set 2, the last, is written.
    for round_in_set in 1..=3 {
        let view = play_round(&app, &game_id, &players).await;
        assert_eq!(view["set_number"], 2);
        assert_eq!(view["round_in_set"], round_in_set);
        assert_eq!(view["mode"], "written");
    }
    let view = current(&app, &game_id).await;
    assert_eq!(view["round_number"], 6);
    assert_eq!(view["phase"], "revealed");
    assert_eq!(view["result"]["ends_set"], true);
    assert_eq!(game_status(&app, &game_id).await, "finished");

    // The final result stays readable, but nothing else can happen.
    let (status, view) = get(&app, &format!("{}/current", rounds(&game_id))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!view["result"].is_null());
    let (status, _) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // There is no manual end any more.
    let (status, _) = post_empty(&app, &format!("/api/v1/game/{game_id}/end")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Vote out `imposter` (who votes for someone else) with everyone's vote.
async fn catch(app: &Router, game_id: &str, players: &[String], imposter: &str) {
    let scapegoat = players.iter().find(|p| *p != imposter).unwrap();
    for voter in players {
        let target = if voter == imposter {
            scapegoat
        } else {
            imposter
        };
        let (status, view) = vote(app, game_id, voter, target).await;
        assert_eq!(status, StatusCode::OK, "{view}");
    }
}

#[tokio::test]
async fn catching_the_imposter_in_the_last_set_finishes_the_game() {
    let app = test_app().await;
    let game_id = create_game_with_sets(&app, 1, 1).await;
    let players = add_players(&app, &game_id, 3).await;

    post_empty(&app, &rounds(&game_id)).await;
    let imposter = imposter_of(&app, &game_id, &players).await;
    start_voting(&app, &game_id, &players).await;
    catch(&app, &game_id, &players, &imposter).await;
    assert_eq!(game_status(&app, &game_id).await, "finished");
    let view = current(&app, &game_id).await;
    assert_eq!(view["round_number"], 1);
    assert!(view["deadline"].is_null(), "no next round after the last");
    assert_eq!(view["result"]["ends_set"], true);
}

#[tokio::test]
async fn written_final_set() {
    let app = test_app().await;
    let game_id = create_game_with_sets(&app, 1, 1).await;
    let players = add_players(&app, &game_id, 4).await;

    let (status, round) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CREATED, "{round}");
    assert_eq!(round["mode"], "written");
    assert!(round["chooser_id"].is_null(), "nobody picks the final set");

    // The imposter knows, and gets a different prompt from everyone else.
    let imposter = imposter_of(&app, &game_id, &players).await;
    let imposter_prompt = assignment(&app, &game_id, &imposter).await["prompt"].clone();
    assert!(imposter_prompt.is_string(), "{imposter_prompt}");
    let innocent = players.iter().find(|p| **p != imposter).unwrap();
    let prompt = assignment(&app, &game_id, innocent).await["prompt"].clone();
    assert!(prompt.is_string());
    assert_ne!(prompt, imposter_prompt);

    // Written rounds take answers, not a thumbs up.
    let (status, _) = ready(&app, &game_id, &players[0]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    for text in ["", "   ", &"x".repeat(201)] {
        let (status, _) = answer(&app, &game_id, &players[0], text).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{text:?}");
    }

    // An answer can be changed until everyone has answered.
    let (status, view) = answer(&app, &game_id, &players[0], "first").await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["ready_ids"], json!([players[0]]));
    assert_eq!(
        view["answers"],
        json!([]),
        "answers are hidden while writing"
    );
    answer(&app, &game_id, &players[0], "  Matilda  ").await;
    for (i, player) in players.iter().enumerate().skip(1) {
        let (status, view) = answer(&app, &game_id, player, &format!("book {i}")).await;
        assert_eq!(status, StatusCode::OK, "{view}");
    }

    // The last answer opens voting at once, with no countdown.
    let view = current(&app, &game_id).await;
    assert_eq!(view["phase"], "voting");
    assert!(view["answer_at"].is_null());
    assert_eq!(view["prompt"], prompt);
    let answers = view["answers"].as_array().unwrap();
    assert_eq!(answers.len(), 4);
    assert_eq!(
        answers[0],
        json!({ "player_id": players[0], "text": "Matilda" })
    );
    assert_eq!(answers[2]["text"], "book 2");

    let (status, _) = answer(&app, &game_id, &players[0], "too late").await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn answers_are_only_for_written_rounds() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let players = add_players(&app, &game_id, 3).await;
    post_empty(&app, &rounds(&game_id)).await;
    let (status, _) = answer(&app, &game_id, &players[0], "hello").await;
    assert_eq!(status, StatusCode::CONFLICT);
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn next_json(socket: &mut Socket) -> Value {
    let message = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
        .await
        .expect("timed out waiting for ws message")
        .expect("socket closed")
        .expect("ws error");
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

#[tokio::test]
async fn websocket_receives_personalized_events() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let players = add_players(&app, &game_id, 4).await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_app = app.clone();
    tokio::spawn(async move { axum::serve(listener, server_app).await.unwrap() });

    let url = format!(
        "ws://{addr}/api/v1/game/{game_id}/ws?player_id={}",
        players[0]
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(url)
        .await
        .expect("ws connect");

    let snapshot = next_json(&mut socket).await;
    assert_eq!(snapshot["type"], "snapshot");
    assert_eq!(snapshot["game"]["id"], game_id.as_str());
    assert!(snapshot["round"].is_null());

    post_empty(&app, &rounds(&game_id)).await;
    let started = next_json(&mut socket).await;
    assert_eq!(started["type"], "round_started");
    assert_eq!(started["round_number"], 1);
    assert_eq!(started["set_number"], 1);
    assert_eq!(started["round_in_set"], 1);
    assert!(started["deadline"].as_i64().is_some(), "{started}");
    assert!(started["server_time"].as_i64().is_some(), "{started}");
    let expected = assignment(&app, &game_id, &players[0]).await;
    assert_eq!(started["assignment"], expected);

    for (i, player) in players.iter().enumerate() {
        ready(&app, &game_id, player).await;
        let message = next_json(&mut socket).await;
        assert_eq!(message["type"], "player_ready");
        assert_eq!(message["player_id"], player.as_str());
        assert_eq!(message["ready"], i as i64 + 1);
        assert_eq!(message["total"], 4);
    }
    let countdown = next_json(&mut socket).await;
    assert_eq!(countdown["type"], "countdown_started", "{countdown}");
    let answer_at = countdown["answer_at"].as_i64().unwrap();
    assert_eq!(countdown["voting_at"].as_i64().unwrap(), answer_at + 20);
    let voting = next_json(&mut socket).await;
    assert_eq!(voting["type"], "voting_started");
    assert!(voting["deadline"].as_i64().is_some());
    assert_eq!(voting["prompt"], current(&app, &game_id).await["prompt"]);
    assert!(voting["prompt"].is_string());
    assert_eq!(voting["answers"], json!([]));

    // Selections aren't announced; submitted votes are.
    select(&app, &game_id, &players[1], &players[3]).await;

    vote(&app, &game_id, &players[1], &players[2]).await;
    let cast = next_json(&mut socket).await;
    assert_eq!(cast["type"], "vote_cast");
    assert_eq!(cast["voter_id"], players[1].as_str());
    assert_eq!(cast["votes"], 1);
    assert_eq!(cast["total"], 4);

    post_empty(&app, &format!("{}/current/reveal", rounds(&game_id))).await;
    let revealed = next_json(&mut socket).await;
    assert_eq!(revealed["type"], "round_revealed");
    assert_eq!(revealed["result"]["round_number"], 1);
    // A single vote catches nobody (or the imposter, ending the set), and
    // there are more sets either way.
    assert!(revealed["next_round_at"].is_i64(), "{revealed}");

    // An unknown player is rejected before the upgrade.
    let bad = format!("ws://{addr}/api/v1/game/{game_id}/ws?player_id=nobody");
    assert!(tokio_tungstenite::connect_async(bad).await.is_err());
}

async fn serve(app: &Router) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_app = app.clone();
    tokio::spawn(async move { axum::serve(listener, server_app).await.unwrap() });
    addr
}

async fn connect_tv(addr: std::net::SocketAddr, game_id: &str) -> Socket {
    let url = format!("ws://{addr}/api/v1/game/{game_id}/imposter/tv");
    tokio_tungstenite::connect_async(url)
        .await
        .expect("tv ws connect")
        .0
}

async fn expect_phase(socket: &mut Socket, round_number: i64, phase: &str) {
    let message = next_json(socket).await;
    assert_eq!(message["type"], "phase_changed", "{message}");
    assert_eq!(message["round_number"], round_number);
    assert_eq!(message["phase"], phase);
}

#[tokio::test]
async fn tv_websocket_streams_round() {
    let app = test_app().await;
    // One set, so it's the written one.
    let game_id = create_game_with_sets(&app, 1, 1).await;
    let addr = serve(&app).await;
    let mut tv = connect_tv(addr, &game_id).await;

    let snapshot = next_json(&mut tv).await;
    assert_eq!(snapshot["type"], "snapshot");
    assert_eq!(snapshot["viewer"], "tv");
    assert_eq!(snapshot["game"]["id"], game_id.as_str());
    assert!(snapshot["round"].is_null());
    assert_eq!(snapshot["voter_ids"], json!([]));

    let mut players = Vec::new();
    for i in 0..4 {
        players.push(add_player(&app, &game_id, &format!("player{i}")).await);
        let joined = next_json(&mut tv).await;
        assert_eq!(joined["type"], "player_joined");
        assert_eq!(joined["player"]["id"], players[i].as_str());
    }

    post_empty(&app, &rounds(&game_id)).await;
    let started = next_json(&mut tv).await;
    assert_eq!(started["type"], "round_started");
    assert_eq!(started["round_number"], 1);
    assert!(started.get("assignment").is_none(), "{started}");
    assert_eq!(started["mode"], "written");
    expect_phase(&mut tv, 1, "answering").await;

    for player in &players {
        answer(&app, &game_id, player, "an answer").await;
        assert_eq!(next_json(&mut tv).await["type"], "player_ready");
    }
    // Written rounds skip the countdown.
    let voting = next_json(&mut tv).await;
    assert_eq!(voting["type"], "voting_started", "{voting}");
    assert!(voting["prompt"].is_string());
    assert_eq!(voting["answers"].as_array().unwrap().len(), 4);
    expect_phase(&mut tv, 1, "voting").await;

    let imposter = imposter_of(&app, &game_id, &players).await;
    let scapegoat = players.iter().find(|p| **p != imposter).unwrap();
    for (i, voter) in players.iter().enumerate() {
        let target = if *voter == imposter {
            scapegoat
        } else {
            &imposter
        };
        vote(&app, &game_id, voter, target).await;
        let cast = next_json(&mut tv).await;
        assert_eq!(cast["type"], "vote_cast");
        assert_eq!(cast["voter_id"], voter.as_str());
        assert!(cast.get("target_id").is_none(), "{cast}");
        assert_eq!(cast["votes"], i as i64 + 1);
    }
    // The last vote reveals the round automatically.
    let revealed = next_json(&mut tv).await;
    assert_eq!(revealed["type"], "round_revealed");
    assert_eq!(revealed["result"]["round_number"], 1);
    assert_eq!(revealed["result"]["voted_out"], imposter.as_str());
    assert_eq!(revealed["result"]["ends_set"], true);
    expect_phase(&mut tv, 1, "revealed").await;

    // Catching the imposter ended the only set, so the game ends.
    assert_eq!(next_json(&mut tv).await["type"], "game_ended");
    let closed = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match tv.next().await {
                None | Some(Err(_)) => break,
                Some(Ok(message)) if message.is_close() => break,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(closed.is_ok(), "tv socket did not close after game_ended");
}

#[tokio::test]
async fn tv_snapshot_lists_voters() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let players = add_players(&app, &game_id, 4).await;
    post_empty(&app, &rounds(&game_id)).await;
    start_voting(&app, &game_id, &players).await;
    vote(&app, &game_id, &players[2], &players[0]).await;
    vote(&app, &game_id, &players[1], &players[0]).await;
    select(&app, &game_id, &players[3], &players[0]).await;

    let addr = serve(&app).await;
    let mut tv = connect_tv(addr, &game_id).await;
    let snapshot = next_json(&mut tv).await;
    assert_eq!(snapshot["round"]["phase"], "voting");
    assert!(snapshot["round"]["assignment"].is_null());
    assert!(snapshot["round"]["own_vote"].is_null());
    assert_eq!(snapshot["round"]["ready_ids"].as_array().unwrap().len(), 4);
    // Only submitted votes, not selections.
    let mut expected = vec![players[1].clone(), players[2].clone()];
    expected.sort();
    assert_eq!(snapshot["voter_ids"], json!(expected));
}

#[tokio::test]
async fn tv_websocket_rejects_unknown_game() {
    let app = test_app().await;
    let addr = serve(&app).await;
    let url = format!("ws://{addr}/api/v1/game/nope/imposter/tv");
    match tokio_tungstenite::connect_async(url).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            assert_eq!(response.status(), StatusCode::NOT_FOUND)
        }
        other => panic!("expected an HTTP 404, got {other:?}"),
    }
}

/// With nobody pressing anything, every timer moves the game along: reading
/// runs out, the countdown and voting run out (counting selections), and the
/// next round starts after the results.
#[tokio::test]
async fn timers_run_the_round() {
    let app = fast_app().await;
    let (status, game) = post(
        &app,
        "/api/v1/game",
        json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 2,
                "read_seconds": 3, "vote_seconds": 3, "results_seconds": 3,
                "write_seconds": 3, "modes": ["raise_hand"] }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let game_id = game["id"].as_str().unwrap().to_string();
    let players = add_players(&app, &game_id, 3).await;

    let (_, round) = post_empty(&app, &rounds(&game_id)).await;
    let started_at = round["deadline"].as_i64().unwrap() - 30;
    // Only one player gets ready; reading runs out anyway.
    ready(&app, &game_id, &players[0]).await;

    let view = wait_for_phase(&app, &game_id, "voting").await;
    let answer_at = view["answer_at"].as_i64().unwrap();
    assert!(
        answer_at >= started_at + 30 + 10,
        "countdown after reading time"
    );

    // One submits, one only selects, one does nothing.
    vote(&app, &game_id, &players[0], &players[1]).await;
    select(&app, &game_id, &players[1], &players[2]).await;

    let view = wait_for_phase(&app, &game_id, "revealed").await;
    assert_eq!(view["round_number"], 1);
    let votes = view["result"]["votes"].as_array().unwrap();
    assert_eq!(votes.len(), 2, "the selection was submitted automatically");
    assert_eq!(view["votes_cast"], 2);

    // That was a tie, so the next round continues the set by itself.
    let view = wait_for_phase(&app, &game_id, "answering").await;
    assert_eq!(view["round_number"], 2);
    assert_eq!(view["round_in_set"], 2);

    // Nobody votes from here on, so both sets run their three rounds, and
    // the written set's writing time runs out too.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while game_status(&app, &game_id).await != "finished" {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the game never finished"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let view = current(&app, &game_id).await;
    assert_eq!(view["round_number"], 6);
    assert_eq!(view["mode"], "written");
}

async fn choose(app: &Router, game_id: &str, player: &str, mode: &str) -> (StatusCode, Value) {
    post(
        app,
        &format!("{}/current/mode", rounds(game_id)),
        json!({ "player_id": player, "mode": mode }),
    )
    .await
}

#[tokio::test]
async fn lists_modes_with_defaults() {
    let app = test_app().await;
    let (status, modes) = get(&app, "/api/v1/imposter/modes").await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = modes
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["raise_hand", "point", "fingers", "object", "emote"]);
    assert_eq!(modes[3]["enabled_by_default"], false);

    // A game that names no modes gets the defaults.
    let game_id = create_game_with(
        &app,
        json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 3 }),
    )
    .await;
    let (_, game) = get(&app, &format!("/api/v1/game/{game_id}")).await;
    assert_eq!(
        game["settings"]["modes"],
        json!(["raise_hand", "point", "fingers", "emote"])
    );
    assert_eq!(game["settings"]["choose_seconds"], 15);

    let (status, body) = post(
        &app,
        "/api/v1/game",
        json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 3, "modes": ["juggling"] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    // Written is kept for the last set; it can't be picked.
    let (status, body) = post(
        &app,
        "/api/v1/game",
        json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 3,
                "modes": ["point", "written"] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn chooser_picks_the_mode() {
    let app = test_app().await;
    let game_id = create_game_with(
        &app,
        json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 3,
                "modes": ["point", "fingers"] }),
    )
    .await;
    let players = add_players(&app, &game_id, 4).await;

    let mut choosers = Vec::new();
    for (set_number, mode, choices) in [
        (1, "fingers", json!(["point", "fingers"])),
        (2, "point", json!(["point"])),
    ] {
        let (status, round) = post_empty(&app, &rounds(&game_id)).await;
        assert_eq!(status, StatusCode::CREATED, "{round}");
        assert_eq!(round["set_number"], set_number);
        assert_eq!(round["phase"], "choosing");
        assert!(round["mode"].is_null());
        assert_eq!(round["choices"], choices, "a mode is played once");
        let chooser = round["chooser_id"].as_str().unwrap().to_string();
        assert!(players.contains(&chooser));
        assert!(!choosers.contains(&chooser), "a new chooser each set");
        // Nobody has a question until the mode is picked.
        assert!(assignment(&app, &game_id, &chooser).await.is_null());

        let other = players.iter().find(|p| **p != chooser).unwrap();
        let (status, _) = choose(&app, &game_id, other, mode).await;
        assert_eq!(status, StatusCode::CONFLICT, "only the chooser picks");
        let (status, _) = choose(&app, &game_id, &chooser, "emote").await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "emote isn't enabled");
        if set_number == 2 {
            let (status, body) = choose(&app, &game_id, &chooser, "fingers").await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
        let (status, _) = ready(&app, &game_id, &chooser).await;
        assert_eq!(status, StatusCode::CONFLICT, "nothing to read yet");

        let (status, view) = choose(&app, &game_id, &chooser, mode).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["phase"], "answering");
        assert_eq!(view["mode"], mode);
        assert!(!view["assignment"].is_null());
        let (status, _) = choose(&app, &game_id, &chooser, mode).await;
        assert_eq!(status, StatusCode::CONFLICT, "the mode is already picked");
        play_current_round(&app, &game_id, &players).await;

        // The rest of the set keeps the mode, with nobody choosing.
        for _ in 2..=3 {
            let view = play_round(&app, &game_id, &players).await;
            assert_eq!(view["result"]["mode"], mode);
            assert!(view["chooser_id"].is_null());
        }
        choosers.push(chooser);
    }

    // The last set is written, and nobody chooses it.
    let (_, round) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(round["set_number"], 3);
    assert_eq!(round["mode"], "written");
    assert!(round["chooser_id"].is_null());
}

/// Ready up and reveal the current round, which is in answering, with
/// nobody voting.
async fn play_current_round(app: &Router, game_id: &str, players: &[String]) -> Value {
    start_voting(app, game_id, players).await;
    reveal(app, game_id).await
}

#[tokio::test]
async fn mode_is_picked_at_random_when_choosing_runs_out() {
    let app = fast_app().await;
    let game_id = create_game_with(
        &app,
        json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 2,
                "choose_seconds": 3, "read_seconds": 300, "modes": ["object", "emote"] }),
    )
    .await;
    let players = add_players(&app, &game_id, 3).await;
    let addr = serve(&app).await;
    let mut tv = connect_tv(addr, &game_id).await;
    assert_eq!(next_json(&mut tv).await["type"], "snapshot");
    let url = format!(
        "ws://{addr}/api/v1/game/{game_id}/ws?player_id={}",
        players[0]
    );
    let (mut phone, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    assert_eq!(next_json(&mut phone).await["type"], "snapshot");

    post_empty(&app, &rounds(&game_id)).await;
    let started = next_json(&mut tv).await;
    assert_eq!(started["type"], "round_started");
    assert_eq!(started["phase"], "choosing");
    assert!(started["chooser_id"].is_string());
    expect_phase(&mut tv, 1, "choosing").await;
    let started = next_json(&mut phone).await;
    assert_eq!(started["type"], "round_started");
    assert!(
        started.get("assignment").is_none(),
        "no assignment while choosing"
    );

    let chosen = next_json(&mut tv).await;
    assert_eq!(chosen["type"], "mode_chosen", "{chosen}");
    let mode = chosen["mode"].as_str().unwrap().to_string();
    assert!(mode == "object" || mode == "emote");
    assert!(chosen.get("assignment").is_none(), "{chosen}");
    expect_phase(&mut tv, 1, "answering").await;

    let chosen = next_json(&mut phone).await;
    assert_eq!(chosen["type"], "mode_chosen");
    assert_eq!(
        chosen["assignment"],
        assignment(&app, &game_id, &players[0]).await
    );

    let view = wait_for_phase(&app, &game_id, "answering").await;
    assert_eq!(view["mode"], mode.as_str());
}

fn kick_uri(game_id: &str, name: &str) -> String {
    format!("/api/v1/game/{game_id}/players/{name}")
}

#[tokio::test]
async fn kicks_a_player_from_the_lobby() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let ann = add_player(&app, &game_id, "Ann Lee").await;
    add_player(&app, &game_id, "Bob").await;

    let (status, player) = call(&app, Method::DELETE, &kick_uri(&game_id, "Ann%20Lee"), None).await;
    assert_eq!(status, StatusCode::OK, "{player}");
    assert_eq!(player["id"], ann);
    assert_eq!(player["name"], "Ann Lee");

    let (_, players) = get(&app, &format!("/api/v1/game/{game_id}/players")).await;
    assert_eq!(players.as_array().unwrap().len(), 1);
    assert_eq!(players[0]["name"], "Bob");

    let (status, _) = call(&app, Method::DELETE, &kick_uri(&game_id, "Ann%20Lee"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, Method::DELETE, &kick_uri("nope", "Bob"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The name is free again.
    add_player(&app, &game_id, "Ann Lee").await;
}

#[tokio::test]
async fn kicking_the_last_unready_player_starts_the_countdown() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let players = add_players(&app, &game_id, 4).await;
    let (status, _) = post_empty(&app, &rounds(&game_id)).await;
    assert_eq!(status, StatusCode::CREATED);
    for player in &players[..3] {
        ready(&app, &game_id, player).await;
    }

    let (status, _) = call(&app, Method::DELETE, &kick_uri(&game_id, "player3"), None).await;
    assert_eq!(status, StatusCode::OK);
    let view = wait_for_phase(&app, &game_id, "voting").await;
    assert_eq!(view["total_players"], 3);
}

#[tokio::test]
async fn kicking_a_player_during_voting() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let players = add_players(&app, &game_id, 5).await;
    post_empty(&app, &rounds(&game_id)).await;
    start_voting(&app, &game_id, &players).await;

    // player0 votes for player4, who is then kicked: that vote is gone.
    vote(&app, &game_id, &players[0], &players[4]).await;
    vote(&app, &game_id, &players[1], &players[0]).await;
    vote(&app, &game_id, &players[2], &players[0]).await;
    let (status, _) = call(&app, Method::DELETE, &kick_uri(&game_id, "player4"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, view) = get(&app, &format!("{}/current", rounds(&game_id))).await;
    assert_eq!(view["phase"], "voting");
    assert_eq!(view["votes_cast"], 2);
    assert_eq!(view["total_players"], 4);

    // player0 can vote again, then kicking the last voter reveals the round.
    let (status, _) = vote(&app, &game_id, &players[0], &players[1]).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::DELETE, &kick_uri(&game_id, "player3"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, view) = get(&app, &format!("{}/current", rounds(&game_id))).await;
    assert_eq!(view["phase"], "revealed");
    assert_eq!(view["result"]["votes"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn kicking_the_chooser_picks_a_mode() {
    let app = test_app().await;
    let game_id = create_game_with(
        &app,
        json!({ "game_type": "imposter", "num_imposters": 1, "num_sets": 3,
                "modes": ["point", "fingers"] }),
    )
    .await;
    let players = add_players(&app, &game_id, 4).await;
    let (_, round) = post_empty(&app, &rounds(&game_id)).await;
    let chooser = round["chooser_id"].as_str().unwrap();
    let index = players.iter().position(|p| p == chooser).unwrap();

    let (status, _) = call(
        &app,
        Method::DELETE,
        &kick_uri(&game_id, &format!("player{index}")),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, view) = get(&app, &format!("{}/current", rounds(&game_id))).await;
    assert_eq!(view["phase"], "answering");
    assert!(view["mode"] == "point" || view["mode"] == "fingers");
    assert!(view["chooser_id"].is_null());
}

#[tokio::test]
async fn kicked_player_socket_closes() {
    let app = test_app().await;
    let game_id = create_game(&app, 1).await;
    let ann = add_player(&app, &game_id, "Ann").await;
    let addr = serve(&app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/api/v1/game/{game_id}/ws?player_id={ann}"
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut socket).await["type"], "snapshot");

    call(&app, Method::DELETE, &kick_uri(&game_id, "Ann"), None).await;
    let event = next_json(&mut socket).await;
    assert_eq!(event["type"], "player_removed");
    assert_eq!(event["player"]["id"], ann);
    assert_eq!(event["total"], 0);
    let rest = tokio::time::timeout(std::time::Duration::from_secs(2), socket.next())
        .await
        .expect("socket closes");
    assert!(matches!(
        rest,
        None | Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) | Some(Err(_))
    ));
}

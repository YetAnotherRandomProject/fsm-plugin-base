//! Plugin d'exemple : message de bienvenue, commande de chat `!hello`, compteur de connexions
//! (stockage du plugin) et blocage facultatif de l'arrêt quand des joueurs sont connectés.
//!
//! Remplacez ce fichier par votre propre logique ; `fsm.rs` contient le client de l'API.

mod fsm;

use fsm::{Fsm, Incoming};
use serde_json::{Value, json};

fn main() {
    let mut fsm = Fsm::connect();
    let init = match fsm.initialize(&["manager.player_joined", "manager.before_stop"]) {
        Ok(v) => v,
        Err(e) => {
            log!("initialisation impossible : {e}");
            return;
        }
    };
    let mut settings = init["settings"].clone();
    log!("plugin démarré, manager {}", init["manager"]["version"]);
    if let Err(e) = fsm.call("commands.register", json!({ "name": "hello", "description": "Dit bonjour" })) {
        log!("commande !hello non enregistrée : {e}");
    }

    while let Some(msg) = fsm.next() {
        match msg {
            Incoming::Event { name, data } if name == "manager.player_joined" => {
                let player = data["player"].as_str().unwrap_or_default().to_string();
                let joins = bump(&mut fsm, &player);
                let text = settings["greeting"].as_str().unwrap_or("Bienvenue {player} !").replace("{player}", &player).replace("{count}", &joins.to_string());
                if let Err(e) = fsm.call("game.chat", json!({ "message": text })) {
                    log!("bienvenue non envoyée : {e}");
                }
            }
            Incoming::Command { name, player, .. } if name == "hello" => {
                let joins = fsm.call("storage.get", json!({ "key": format!("joins.{player}") })).ok().and_then(|v| v.as_u64()).unwrap_or(0);
                let _ = fsm.call("game.chat", json!({ "message": format!("Bonjour {player} ! ({joins} connexions)") }));
            }
            Incoming::Settings(s) => settings = s,
            Incoming::Request { id, method, params } => {
                let result = match method.as_str() {
                    "hook" if params["name"] == "manager.before_stop" => before_stop(&mut fsm, &settings),
                    _ => json!({}),
                };
                fsm.reply(id, result);
                if method == "shutdown" {
                    break;
                }
            }
            _ => {}
        }
    }
    log!("plugin arrêté");
}

/// Incrémente le nombre de connexions du joueur ; renvoie la nouvelle valeur.
fn bump(fsm: &mut Fsm, player: &str) -> u64 {
    let key = format!("joins.{player}");
    let n = fsm.call("storage.get", json!({ "key": key })).ok().and_then(|v| v.as_u64()).unwrap_or(0) + 1;
    let _ = fsm.call("storage.set", json!({ "key": key, "value": n }));
    n
}

/// Refuse l'arrêt si le réglage est activé et que des joueurs sont connectés.
fn before_stop(fsm: &mut Fsm, settings: &Value) -> Value {
    if settings["block_stop_with_players"] != json!(true) {
        return json!({});
    }
    let players = fsm.call("game.status", json!({})).ok().and_then(|s| s["players"].as_array().map(Vec::len)).unwrap_or(0);
    if players > 0 {
        json!({ "cancel": true, "reason": format!("{players} joueur(s) connecté(s)") })
    } else {
        json!({})
    }
}

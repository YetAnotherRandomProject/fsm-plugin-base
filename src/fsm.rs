#![allow(dead_code)] // client complet : l’exemple n’en utilise qu’une partie
//! Client minimal de l'API des plugins du Factorio Server Manager (JSON-RPC 2.0 sur stdin/stdout,
//! un message par ligne). Voir docs/PLUGINS.md du dépôt FactorioServerManager.
//!
//! Ce fichier se copie tel quel dans un plugin : il ne dépend que de `serde_json`.

use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, channel};

/// Message reçu du manager.
pub enum Incoming {
    /// Notification `event` : `name`, `data`, `at`.
    Event { name: String, data: Value },
    /// Notification `command` : commande de chat `!name` tapée par `player`.
    Command { name: String, player: String, args: String },
    /// Notification `settings_changed`.
    Settings(Value),
    /// Requête qui attend une réponse (`hook`, `service`, `shutdown`, …) : répondre avec `reply`.
    Request { id: Value, method: String, params: Value },
}

pub struct Fsm {
    rx: Receiver<Value>,
    queue: VecDeque<Value>,
    next: u64,
}

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn write(msg: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{msg}");
    let _ = out.flush();
}

/// Écrit dans le journal du plugin (stderr, visible dans l'interface du manager).
#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { eprintln!($($t)*) };
}

impl Fsm {
    /// Lit stdin dans un fil séparé. Attendre ensuite la requête `initialize` avec `initialize`.
    pub fn connect() -> Fsm {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        Fsm { rx, queue: VecDeque::new(), next: 1 }
    }

    /// Attend `initialize`, répond avec les abonnements et renvoie ses paramètres
    /// (`settings`, `data_dir`, `game`…).
    pub fn initialize(&mut self, subscribe: &[&str]) -> Result<Value, Error> {
        loop {
            let msg = self.rx.recv().map_err(|_| Error("le manager a fermé la connexion".into()))?;
            if msg["method"] == "initialize" {
                self.reply(msg["id"].clone(), json!({ "subscribe": subscribe }));
                return Ok(msg["params"].clone());
            }
        }
    }

    /// Appelle une méthode du manager et attend sa réponse (les autres messages sont gardés).
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        let id = self.next;
        self.next += 1;
        write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let msg = self.rx.recv().map_err(|_| Error("le manager a fermé la connexion".into()))?;
            if msg.get("method").is_none() && msg["id"] == json!(id) {
                return match msg.get("error") {
                    Some(e) if !e.is_null() => Err(Error(e["message"].as_str().unwrap_or("erreur").to_string())),
                    _ => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                };
            }
            self.queue.push_back(msg);
        }
    }

    /// Notification au manager (pas de réponse).
    pub fn notify(&self, method: &str, params: Value) {
        write(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Répond à une requête du manager.
    pub fn reply(&self, id: Value, result: Value) {
        write(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Prochain message du manager ; `None` quand il a fermé la connexion.
    pub fn next(&mut self) -> Option<Incoming> {
        loop {
            let msg = match self.queue.pop_front() {
                Some(m) => m,
                None => self.rx.recv().ok()?,
            };
            let params = msg.get("params").cloned().unwrap_or(Value::Null);
            let method = msg["method"].as_str().unwrap_or_default().to_string();
            if let Some(id) = msg.get("id").filter(|v| !v.is_null()) {
                if method.is_empty() {
                    continue; // réponse tardive à un appel abandonné
                }
                return Some(Incoming::Request { id: id.clone(), method, params });
            }
            let s = |k: &str| params[k].as_str().unwrap_or_default().to_string();
            match method.as_str() {
                "event" => return Some(Incoming::Event { name: s("name"), data: params["data"].clone() }),
                "command" => return Some(Incoming::Command { name: s("name"), player: s("player"), args: s("args") }),
                "settings_changed" => return Some(Incoming::Settings(params["settings"].clone())),
                _ => {}
            }
        }
    }
}

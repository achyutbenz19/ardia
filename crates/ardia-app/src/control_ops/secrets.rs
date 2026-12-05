use super::table::socket_methods;
use ardia_engine::Services;
use serde_json::{Value, json};

use super::kit::{EngineTarget, didnt, engine_failed, engine_target, failed, later, now};
use super::table::Done;
use crate::coordinator::AppCoordinator;
use crate::ipc::ControlError;

fn manager_title(c: &AppCoordinator, t: &EngineTarget) -> Option<String> {
    use ardia_ui::UiHost;
    let s = now(c);
    let plugins: Vec<ardia_ui::settings::extras::ManagerPlugin> = c
        .plugin_rows()
        .into_iter()
        .filter_map(|row| c.plugin_detail(&row.name))
        .filter(|d| d.active && d.password_manager)
        .map(|d| ardia_ui::settings::extras::ManagerPlugin {
            name: d.name,
            title: d.title,
            built_in: d.official,
        })
        .collect();
    let stored = ardia_ui::settings::extras::stored_choice(&s, &t.profile);
    let effective = ardia_ui::settings::extras::effective_choice(stored.as_deref(), &plugins);
    let name = ardia_ui::settings::extras::choice_plugin(&effective)?;
    plugins
        .into_iter()
        .find(|p| p.name == name)
        .map(|p| p.title)
}

fn ardia_keeps_passwords(c: &AppCoordinator, t: &EngineTarget) -> Result<(), ControlError> {
    let Some(title) = manager_title(c, t) else {
        return Ok(());
    };
    ardia_telemetry::counts::count("cli_socket_password_manager_refusals");
    Err(ControlError::new(
        "password_manager_plugin",
        format!(
            "This profile's passwords are kept by {title}; Ardia's own password store isn't used."
        ),
    ))
}

fn target(c: &AppCoordinator, p: &Value, done: Done) -> Option<(EngineTarget, Done)> {
    match engine_target(c, p) {
        Ok(t) => Some((t, done)),
        Err(e) => {
            done(Err(e));
            None
        }
    }
}

fn logins(reply: &Value) -> Vec<Value> {
    reply
        .get("passwords")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|row| {
            json!({
                "origin": row.get("origin").cloned().unwrap_or(json!("")),
                "username": row.get("username").cloned().unwrap_or(json!("")),
                "created": row.get("created").cloned().unwrap_or(Value::Null),
                "modified": row.get("modified").cloned().unwrap_or(Value::Null),
            })
        })
        .collect()
}

fn passwords_list(c: &AppCoordinator, _: u64, p: Value, done: Done) {
    let Some((t, done)) = target(c, &p, done) else {
        return;
    };
    if let Err(e) = ardia_keeps_passwords(c, &t) {
        return done(Err(e));
    }
    let reply = Services::new(t.engine.as_ref(), &t.dir).passwords().list();
    later(c, done, async move {
        Ok(Value::Array(logins(&reply.await.map_err(engine_failed)?)))
    });
}

fn passwords_remove(c: &AppCoordinator, connection: u64, p: Value, done: Done) {
    let Some((t, done)) = target(c, &p, done) else {
        return;
    };
    if let Err(e) = ardia_keeps_passwords(c, &t) {
        return done(Err(e));
    }
    let origin = p["origin"].as_str().unwrap_or_default().to_owned();
    let username = p["username"].as_str().unwrap_or_default().to_owned();
    let weak = c.weak();
    later(c, done, async move {
        let saved = |list: &[Value]| {
            list.iter()
                .any(|row| row["origin"] == origin.as_str() && row["username"] == username.as_str())
        };
        let before = logins(
            &Services::new(t.engine.as_ref(), &t.dir)
                .passwords()
                .list()
                .await
                .map_err(engine_failed)?,
        );
        if !saved(&before) {
            return Err(ControlError::new(
                "no_window",
                "There's no saved login with that origin and username.",
            ));
        }
        let c = weak
            .upgrade()
            .ok_or_else(|| failed(crate::ipc::LEFT_BEFORE_ANSWER))?;
        if !c.program_control_on() || !c.control_connection_live(connection) {
            return Err(failed(super::kit::STOPPED));
        }
        drop(c);
        Services::new(t.engine.as_ref(), &t.dir)
            .passwords()
            .remove(&origin, &username)
            .await
            .map_err(engine_failed)?;
        let after = logins(
            &Services::new(t.engine.as_ref(), &t.dir)
                .passwords()
                .list()
                .await
                .map_err(engine_failed)?,
        );
        if saved(&after) {
            return Err(didnt("the login is still saved."));
        }
        Ok(json!({ "ok": true }))
    });
}

fn autofill_list(c: &AppCoordinator, _: u64, p: Value, done: Done) {
    let Some((t, done)) = target(c, &p, done) else {
        return;
    };
    let addresses = Services::new(t.engine.as_ref(), &t.dir)
        .autofill()
        .addresses();
    let cards = Services::new(t.engine.as_ref(), &t.dir).autofill().cards();
    later(c, done, async move {
        let addresses = addresses.await.map_err(engine_failed)?;
        let cards = cards.await.map_err(engine_failed)?;
        let field = |row: &Value, key: &str| row.get(key).cloned().unwrap_or(Value::Null);
        let cards: Vec<Value> = cards
            .get("cards")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|c| {
                json!({
                    "id": field(c, "id"),
                    "name": field(c, "name"),
                    "network": field(c, "network"),
                    "last4": field(c, "last4"),
                    "expMonth": field(c, "expMonth"),
                    "expYear": field(c, "expYear"),
                    "created": field(c, "created"),
                    "modified": field(c, "modified"),
                })
            })
            .collect();
        Ok(json!({
            "addresses": addresses.get("addresses").cloned().unwrap_or(json!([])),
            "cards": cards,
        }))
    });
}

socket_methods! {
    old_later( "passwords.list", false, "Saved logins: origin and username only, never the password", "[{origin, username, created, modified}]", passwords_list, None ),
    old_later( "passwords.remove", true, "Delete a saved login", "{ok}", passwords_remove, None ),
    old_later( "autofill.list", false, "Saved addresses, and cards by network, last four digits and expiry, never the number", "{addresses, cards}", autofill_list, None ),
}

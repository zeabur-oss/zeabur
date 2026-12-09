//! Prints the NetworkPolicy of the cluster suggestion `store-open` for one store, as JSON for
//! `kubectl apply -f -`: `store-policy <policy> <Zeabur's namespace>`.

use std::io::Write as _;

use zeabur_model::kernel::isolation::{STORE_FENCES, store_policy};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (Some(name), Some(namespace)) = (args.next(), args.next()) else {
        return Err("usage: store-policy <policy> <Zeabur's namespace>".to_owned());
    };
    let fence = STORE_FENCES
        .into_iter()
        .find(|fence| fence.policy == name)
        .ok_or_else(|| format!("Zeabur has no policy {name:?} for a store"))?;
    let policy =
        serde_json::to_string(&store_policy(&fence, &namespace)).map_err(|e| e.to_string())?;
    std::io::stdout()
        .write_all(policy.as_bytes())
        .map_err(|e| e.to_string())
}

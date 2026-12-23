//! Property-style fuzz test for payment id generation.
//!
//! Submits a large, pseudo-randomly generated sequence of payments and checks
//! that every generated id is unique and never collides with a registry key
//! (VASP addresses, admin address, or the instance-storage symbol keys).
//!
//! The run is deterministic: a fixed seed drives a small xorshift PRNG, and the
//! iteration count defaults to `DEFAULT_ITERATIONS`. CI runs the default; the
//! scheduled workflow (.github/workflows/fuzz.yml) sets
//! `PAYMENT_ID_FUZZ_ITERATIONS` for longer campaigns, and prints a
//! machine-readable `payment_id_fuzz seed=... iterations=...` line so failures
//! can be reproduced from the captured log. A value that is set but does not
//! parse as a positive integer fails the run instead of silently using the
//! default.

use crate::{ComplyRailContract, ComplyRailContractClient, PaymentStatus};
use soroban_sdk::{
    symbol_short, testutils::Address as _, xdr::ToXdr, Address, Bytes, BytesN, Env, String,
};
use std::collections::HashSet;
use std::println;

const DEFAULT_ITERATIONS: u32 = 256;
const SEED: u64 = 0x5EED_C0FF_EE15_D00D;
const VASP_COUNT: usize = 5;
const THRESHOLD: i128 = 10_000_000_000;

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

const ITERATIONS_VAR: &str = "PAYMENT_ID_FUZZ_ITERATIONS";

/// Resolves the iteration count from the raw value of `ITERATIONS_VAR`.
///
/// An unset variable selects `DEFAULT_ITERATIONS`. A variable that is set but
/// is not a positive integer is an error: silently falling back to the
/// default would make a mistyped long campaign look like it ran.
fn parse_iterations(raw: Option<&str>) -> Result<u32, std::string::String> {
    let Some(raw) = raw else {
        return Ok(DEFAULT_ITERATIONS);
    };
    match raw.trim().parse::<u32>() {
        Ok(0) => Err(std::format!(
            "{ITERATIONS_VAR}=\"{raw}\" must be a positive integer, got 0"
        )),
        Ok(n) => Ok(n),
        Err(e) => Err(std::format!(
            "{ITERATIONS_VAR}=\"{raw}\" is not a valid positive integer: {e}"
        )),
    }
}

fn iterations() -> u32 {
    let raw = match std::env::var(ITERATIONS_VAR) {
        Ok(v) => Some(v),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(v)) => {
            panic!("{ITERATIONS_VAR} is not valid UTF-8: {v:?}")
        }
    };
    parse_iterations(raw.as_deref()).unwrap_or_else(|e| panic!("{e}"))
}

fn bytes_to_vec(bytes: &Bytes) -> std::vec::Vec<u8> {
    bytes.iter().collect()
}

#[test]
fn fuzz_payment_ids_are_unique_and_never_collide_with_registry_keys() {
    let env = Env::default();
    env.mock_all_auths();
    env.cost_estimate().budget().reset_unlimited();

    let contract_id = env.register(ComplyRailContract, ());
    let client = ComplyRailContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    client.initialize(&admin);

    let jurisdiction = String::from_str(&env, "US");
    let name = String::from_str(&env, "Fuzz VASP");
    let public_key = BytesN::from_array(&env, &[7u8; 32]);

    let vasps: std::vec::Vec<Address> = (0..VASP_COUNT)
        .map(|_| {
            let vasp = Address::generate(&env);
            client.register_vasp(&admin, &vasp, &name, &jurisdiction, &public_key, &None);
            vasp
        })
        .collect();

    let asset = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    client.set_threshold(&admin, &asset, &jurisdiction, &THRESHOLD);

    // Every key the registry stores under, encoded as XDR so it can be compared
    // byte-for-byte with payment ids regardless of the key's Rust type.
    // Built from the keys the contract actually writes (#89):
    //   instance: init, frozen, admins, admin (per-admin), min_appr, vasps, pay_ids, prop (per-proposal), pidx (pidxcnt/pidxpg prefix)
    //   persistent: counter, vasp entries (per-address), payment entries (per-id), att_hash (per-hash)
    //   tuple-key prefixes: thr (threshold per asset+jurisdiction), pidx (pidxcnt/pidxpg), admin (per-admin), prop (per-proposal)
    // Note: "thresh" was listed in the original but is not a key the contract uses; the actual
    // threshold key is a 3-tuple (thr, asset, jurisdiction) — checked via prefix below (#89).
    let mut registry_keys: HashSet<std::vec::Vec<u8>> = HashSet::new();
    for addr in vasps.iter().chain([&admin, &asset, &contract_id]) {
        registry_keys.insert(bytes_to_vec(&addr.clone().to_xdr(&env)));
    }
    for sym in [
        symbol_short!("init"),
        symbol_short!("frozen"),
        symbol_short!("admins"),
        symbol_short!("admin"),
        symbol_short!("min_appr"),
        symbol_short!("vasps"),
        symbol_short!("pay_ids"),
        symbol_short!("prop"),
        symbol_short!("counter"),
        symbol_short!("pidxcnt"),
        symbol_short!("pidxpg"),
    ] {
        registry_keys.insert(bytes_to_vec(&sym.to_xdr(&env)));
    }
    // Tuple-key prefixes: a payment id must not equal the XDR of any prefix symbol
    // used to build tuple storage keys (thr, admin, prop, pidxcnt, pidxpg) (#89).
    // The full tuple key differs from a bare payment id, but the prefix itself must
    // not collide to rule out accidental overlap.
    let tuple_prefix_syms = [
        symbol_short!("thr"),
        symbol_short!("admin"),
        symbol_short!("prop"),
        symbol_short!("pidxcnt"),
        symbol_short!("pidxpg"),
        symbol_short!("att_hash"),
    ];
    let tuple_prefix_encodings: std::vec::Vec<std::vec::Vec<u8>> = tuple_prefix_syms
        .iter()
        .map(|s| bytes_to_vec(&s.to_xdr(&env)))
        .collect();

    let n = iterations();
    println!("payment_id_fuzz seed={SEED:#018x} iterations={n}");
    let mut rng = XorShift64(SEED);
    let mut seen: HashSet<[u8; 32]> = HashSet::new();
    let mut sent_per_vasp = [0u32; VASP_COUNT];

    for i in 0..n {
        let from = rng.below(VASP_COUNT);
        let to = (from + 1 + rng.below(VASP_COUNT - 1)) % VASP_COUNT;
        let amount = 1 + (rng.next() % (2 * THRESHOLD as u64)) as i128;

        let id = client.submit_payment(&vasps[from], &vasps[to], &beneficiary, &asset, &amount);
        let raw = id.to_array();

        assert!(seen.insert(raw), "duplicate payment id at iteration {i}");
        assert!(
            !registry_keys.contains(raw.as_slice()),
            "payment id equals a registry key at iteration {i}"
        );
        assert!(
            !registry_keys.contains(&bytes_to_vec(&id.clone().to_xdr(&env))),
            "payment id key encoding equals a registry key at iteration {i}"
        );
        // A payment id must not equal any tuple-key prefix (#89).
        for prefix in &tuple_prefix_encodings {
            assert!(
                raw.as_slice() != prefix.as_slice(),
                "payment id equals a tuple-key prefix at iteration {i}"
            );
        }

        let record = client
            .get_payment(&id)
            .expect("payment not stored under its id");
        assert_eq!(record.id, id);
        assert_eq!(record.amount, amount);
        let expected = if amount < THRESHOLD {
            PaymentStatus::Released
        } else {
            PaymentStatus::Pending
        };
        assert_eq!(record.status, expected);

        sent_per_vasp[from] += 1;
    }

    assert_eq!(seen.len() as u32, n);
    assert_eq!(client.get_payment_count(), n as u64);

    // Writing payments must not have clobbered any registry entry.
    assert_eq!(client.get_admins().len(), 1);
    assert_eq!(client.get_threshold(&asset, &jurisdiction), Some(THRESHOLD));
    for (idx, vasp) in vasps.iter().enumerate() {
        let entry = client.get_vasp(vasp);
        assert_eq!(&entry.address, vasp);
        assert_eq!(
            client.get_payments_by_vasp(vasp, &true).len(),
            sent_per_vasp[idx]
        );
    }
}

#[test]
fn parse_iterations_defaults_when_unset() {
    assert_eq!(parse_iterations(None), Ok(DEFAULT_ITERATIONS));
}

#[test]
fn parse_iterations_accepts_positive_integers() {
    assert_eq!(parse_iterations(Some("1")), Ok(1));
    assert_eq!(parse_iterations(Some(" 100000 ")), Ok(100_000));
}

#[test]
fn parse_iterations_rejects_values_that_do_not_parse() {
    for bad in ["", "abc", "10k", "-5", "1.5", "99999999999"] {
        let err = parse_iterations(Some(bad)).unwrap_err();
        assert!(err.contains(ITERATIONS_VAR), "error for {bad:?}: {err}");
    }
}

#[test]
fn parse_iterations_rejects_zero() {
    assert!(parse_iterations(Some("0")).is_err());
}

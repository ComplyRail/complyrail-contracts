# Emergency Response Runbook — Registry Freeze

This covers the contract's only emergency switch: the registry-freeze flag
(`frozen`, introduced in #49). It does not cover the Soroban network itself,
only actions available through this contract's own functions.

## What the freeze does

`set_registry_frozen(caller, frozen)` sets a stored `frozen` flag. While it is
`true`:

- `submit_payment` refuses every call (`assert!(!is_registry_frozen(), "registry is frozen")`).

Freezing does **not** block any other function. VASP registration/renewal/status
changes, attestations on already-submitted payments, admin release/reject,
reclaim, and pruning all continue to work while frozen. Treat the freeze as
"stop new payments," not as a full contract pause.

## Who may act

`set_registry_frozen` and `set_approval_threshold` both call
`require_admin`, which checks the caller against the addresses stored via
`add_admin`/`initialize`. There is no separate "incident responder" role —
authorization is "any address currently in `get_admins()`."

- If the approval threshold (`get_approval_threshold()`) is `1`, a single
  admin's call takes effect immediately.
- If it is greater than `1`, `set_registry_frozen` instead opens a proposal
  (`propose_action`/`approve_action`) that needs that many admin approvals
  before the freeze actually takes effect. Check `get_approval_threshold()`
  first so you know whether you're freezing immediately or only proposing.

## How to pause (freeze)

Using the Stellar CLI, against the contract ID and network used by this
deployment (see `DEPLOYMENT.md`/`TESTNET.md` for `CONTRACT_ID`/`NETWORK`):

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source <admin-identity> \
  --network "$NETWORK" \
  -- \
  set_registry_frozen --caller <admin-address> --frozen true
```

Then confirm:

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" --network "$NETWORK" \
  -- is_registry_frozen
```

If the threshold is above 1, the first call above returns a proposal ID
instead of taking effect. Share that ID with the other admins so they can
call `approve_action --caller <their-address> --proposal_id <id>` until the
threshold is met.

## How to unpause (unfreeze)

Same call with `--frozen false`:

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source <admin-identity> \
  --network "$NETWORK" \
  -- \
  set_registry_frozen --caller <admin-address> --frozen false
```

Before unfreezing, confirm the incident is actually resolved — unfreezing
immediately re-enables `submit_payment` for every registered, active VASP.

## Key rotation

The contract has **no function to remove or rotate an existing admin key**.
`add_admin` can only add a new admin (up to `MAX_ADMINS = 16`); there is no
`remove_admin`, `set_admin`, or `transfer_admin`. Once an address is added
via `initialize` or `add_admin`, it remains a valid admin signer for the
life of the deployment.

Practical consequence for incident response: if an admin key is believed
compromised, the only available mitigation today is to **add replacement
admin keys** (`add_admin`, itself admin-gated) and stop using the
compromised key going forward — the compromised key cannot be revoked
on-chain. Raising `set_approval_threshold` so that a single compromised key
can no longer unilaterally freeze/unfreeze or change the threshold is the
other available mitigation, and should be done *before* an incident, not
during one, since changing the threshold itself requires admin approval(s).

A follow-up issue to add real key revocation (`remove_admin`) would close
this gap; until then, document this limitation rather than assume rotation
is possible.

## Testnet validation

Not run here. Executing these steps against a live testnet deployment
requires a deployed contract instance, funded admin identities, and the
`CONTRACT_ID`/`NETWORK` values from an actual `DEPLOYMENT.md`-style
deployment log — none of which exist in this local clone/review context.
This checklist item is intentionally left for whoever next performs a real
testnet deployment, rather than fabricated here.

# Triage: use temporary storage for recomputable data (#65)

## Checked

The storage layout in `src/lib.rs` is as follows:

**Instance storage** (`env.storage().instance()`):
- `init` — initialization sentinel flag.
- `admins` — the list of admin addresses.
- `admin:<addr>` — per-admin boolean used for O(1) admin lookup.
- `min_appr` — the current approval threshold.
- `frozen` — the registry-frozen flag.
- `vasps` — the enumerable list of registered VASP addresses.
- `pay_ids` — the global list of payment IDs.
- `thr:<asset>:<jurisdiction>` — compliance threshold rules.
- `prop:<id>` — governance proposal records.
- `prop_ctr` — the proposal ID counter.
- `prop_gc` — the proposal GC cursor.

**Persistent storage** (`env.storage().persistent()`) with `extend_ttl` on writes and payment-dependent reads:
- `<vasp_address>` — `VaspEntry` records for each registered VASP.
- `<payment_id>` — `PaymentRecord` for each submitted payment.
- `counter` — the payment ID counter (a `u64`), kept persistent so payment
  ID generation does not rewrite the instance entry that holds the admin list.
- `pidxcnt:<vasp>:<bool>` — per-VASP payment index entry count (sender or receiver).
- `pidxpg:<vasp>:<bool>:<n>` — per-VASP payment index pages, each holding up
  to `PIDX_PAGE_SIZE` (200) payment IDs.
- `att_hash:<hash>` — deduplication index mapping an attestation hash to its
  payment ID, so the same IVMS101 message cannot cover two payments.

**No temporary storage** is in use. Temporary entries are not used because they
expire, and an expired index cannot be rebuilt without a separate durable list
of IDs. The payment counter, VASP records, and all index pages must remain
durable, so they live in persistent storage. Writes, `get_vasp`, payment
submission, and index reads refresh TTL where appropriate; permissionless
`bump_vasp_ttl` and `bump_payment_index_ttl` calls provide an explicit
keep-alive path for idle registrations. This storage TTL is independent of
the VASP's business `expires_at` (whose configured maximum is 3,650 days).

## Why no code change was made

Persistent storage with `extend_ttl` is the correct tier for all data the
contract cannot afford to lose. The earlier concern about `instance()` for
payments and thresholds no longer applies: payments and VASPs now live in
persistent storage, and the counter is also persistent. Thresholds and
governance entries remain in instance storage, which is appropriate for
small, frequently-read global configuration.

Moving any of these entries to the temporary tier would require a rebuild path
and a durable enumeration of IDs to rebuild from — neither of which exists
today. The constraints recorded in the original note still hold.

## Conclusion

The original conclusion ("no code change") is kept, but for a different reason
than stated before. The contract's current storage layout already separates
concerns correctly: short-lived governance flags in instance, durable payment
and VASP data in persistent with TTL extension. The temporary tier is not
needed and would add operational risk without benefit.

## Next steps

1. If a future large-scale deployment finds persistent storage costs too high,
   identify which derived index entries (not raw records) could be rebuilt on
   demand and decide whether a rebuild path is worth implementing.
2. Keep the `extend_ttl` calls present on every persistent write and preserve
   TTL refreshes on payment-dependent reads and public keep-alive entry points.

# Performance & Instruction Count Budget

Soroban charges fees based on CPU instruction counts. This document records the baseline instruction counts for key governance operations and defines the CI regression gate.

## Instruction Count Baselines

These baselines are stored in `contracts/governance/src/benchmarks.rs` as constants. CI fails if any operation exceeds its baseline by more than 10%.

| Operation | Baseline (instructions) | CI Limit (+10%) |
|-----------|------------------------|-----------------|
| `create_proposal` | 5,000,000 | 5,500,000 |
| `cast_vote` | 5,000,000 | 5,500,000 |
| `finalise` | 5,000,000 | 5,500,000 |

Soroban's per-transaction limit is **100,000,000 instructions**. All governance operations consume well under 10% of that budget.

## Scaling Analysis

- **`create_proposal`**: O(1) — reads token supply once, writes one proposal record.
- **`cast_vote`**: O(1) — reads voter balance at snapshot ledger, writes vote record and updated proposal totals. Cost does not grow with total voter count.
- **`finalise`**: O(1) — reads proposal totals (accumulated during voting), performs arithmetic checks, writes one state update.

## Running Benchmarks Locally

```bash
cargo test bench_ --features testutils -- --nocapture
```

This prints instruction counts for each operation and asserts they stay within the 10% regression threshold.

## CI Integration

The `benchmark` job in `.github/workflows/ci.yml` runs `cargo test bench_` on every push and pull request to `main` and `develop`. The job fails if any benchmark assertion fails, blocking the merge.

## Methodology

Benchmarks use the Soroban SDK's `env.budget().reset_default()` and `env.budget().instructions_consumed()` to measure the exact instruction count of each operation in isolation. Each benchmark:

1. Sets up a fresh environment with deployed contracts
2. Resets the budget immediately before the operation under test
3. Reads the consumed instruction count after the call
4. Asserts the count is within the allowed threshold

## Load Testing

Instruction count budgets cover on-chain cost, but they do not tell us how the RPC layer behaves under a traffic spike (for example, during a high-profile vote). Load tests exercise the deployed testnet contracts end-to-end through the RPC endpoint using [k6](https://k6.io/).

### SLO Thresholds

Every load test run is gated on the following service-level objectives:

| Metric | Threshold |
|--------|-----------|
| p95 response time | < 2 s |
| Error rate | < 1% |

The thresholds are defined once in `loadtest/config.js` and imported by each scenario, so the k6 `thresholds` block fails the run (non-zero exit code) if either SLO is breached.

### Scenarios

The k6 scripts live in `loadtest/`:

- `loadtest/proposal-fetch.js` — reads proposals via the RPC `getLedgerEntries` / simulation path, exercising the proposal fetch flow.
- `loadtest/vote-submit.js` — builds, simulates and submits `cast_vote` transactions, exercising the vote submit flow.
- `loadtest/config.js` — shared configuration: RPC URL, contract IDs, funded test accounts, SLO thresholds and scenario stages.

Each scenario is tagged (`flow:proposal_fetch`, `flow:vote_submit`) so results can be broken down per flow.

### Running Locally

Point the scripts at a testnet RPC endpoint and a set of funded test accounts:

```bash
export RPC_URL=https://soroban-testnet.stellar.org
export GOVERNANCE_CONTRACT_ID=<contract-id>
export TEST_ACCOUNTS=<secret-key-1>,<secret-key-2>
k6 run loadtest/proposal-fetch.js
k6 run loadtest/vote-submit.js
```

Results are written to `loadtest/results/` as a JSON summary (`--summary-export`) and as a k6 JSON stream, so they can be inspected or compared locally.

### Scheduled CI Workflow

The `loadtest` job in `.github/workflows/loadtest.yml` runs the scenarios against testnet on a schedule (nightly via `cron`) and can also be triggered manually with `workflow_dispatch`. The job:

1. Installs k6
2. Runs each scenario with `--summary-export` and `--out json`
3. Uploads the result files as CI artefacts
4. Compares the run against the previous baseline and fails on regression

### Artefacts and Baseline Comparison

Each run uploads its result files as a workflow artefact named `loadtest-results-<run-id>`, retained per the repository's artefact retention policy. The latest successful run's summary is also committed/published as the baseline (`loadtest/baseline.json`).

A comparison step (`loadtest/compare.js`) diffs the current run against the baseline:

- p95 response time must not regress beyond the SLO (and beyond a small tolerance versus the previous run)
- error rate must remain under 1%
- any breach fails the workflow, surfacing RPC bottlenecks before they reach production

## Concurrent Vote Load Test

`loadtest/vote-submit.js` includes a concurrency scenario that submits **50 concurrent `cast_vote` transactions** in the same ledger window to verify that Soroban's per-ledger resource limits do not cause silent failures when many voters act at once.

### What It Measures

| Metric | Description |
|--------|-------------|
| Success rate | Percentage of the 50 submitted transactions that reach `SUCCESS` on-chain |
| Confirmation latency | Time from submission to the transaction appearing in a closed ledger (p50 / p95 / max) |
| Failure breakdown | Counts per failure mode (see below) |

The scenario records a custom k6 metric (`vote_submit_success_rate`) and a trend (`vote_confirm_latency_ms`), and the run fails if the success rate drops below 99% or p95 confirmation latency exceeds the SLO.

### Expected Throughput Per Ledger

Soroban enforces per-ledger limits on CPU instructions, read/write footprint and ledger entry sizes. Each `cast_vote` costs roughly **5,000,000 instructions** (see the baseline table above), so the instruction budget alone allows many votes per ledger. In practice the binding constraints are:

- **Ledger close time**: Stellar closes a ledger roughly every 5 seconds, so throughput is bounded by how many transactions the network includes per ledger.
- **Footprint / write set**: each vote writes a vote record and updates proposal totals, so the number of distinct entries touched per ledger grows linearly with concurrent voters.
- **Transaction set size**: the ledger's transaction set has a maximum size; once full, additional transactions are queued for the next ledger rather than failing.

Expected behaviour for the 50-voter scenario:

- **Typical**: all 50 transactions are included within 1–2 ledgers (~5–10 s), success rate 100%.
- **Contended**: if the ledger transaction set fills, the excess transactions are deferred to the next ledger; confirmation latency rises but the success rate stays at 100%.
- **Resource-limited**: if the per-ledger footprint or instruction budget is exhausted, transactions are rejected with a resource-limit error rather than silently dropped — these are counted in the failure breakdown.

### Failure Modes

| Failure mode | Symptom | Handling |
|--------------|---------|----------|
| `txTooLate` / `txTooEarly` | Transaction's time bounds expired before inclusion | Rebuild with fresh time bounds and resubmit |
| `txBadSeq` | Sequence number already consumed (duplicate or racing submission) | Refresh account sequence and rebuild |
| `txInsufficientFee` | Fee below the current network base fee (surge pricing) | Resubmit with a higher fee via fee-bump |
| Resource limit exceeded | Per-ledger CPU/footprint limit hit | Retry in a later ledger; spread submissions across ledgers |
| `txNoAccount` / unfunded | Test account not funded or not created | Fail fast; check `TEST_ACCOUNTS` setup |

### Fee-Bump Retry Strategy

Failed submissions are retried using a **fee-bump transaction** rather than resubmitting the original:

1. The inner transaction (the signed `cast_vote`) is wrapped in a fee-bump transaction signed by a separate fee-source account.
2. The fee-bump fee is set to `max(baseFee * 2, previousFee * 1.5)` to outbid surge pricing.
3. Retries use exponential backoff (starting at 1 ledger, capped at 5 ledgers) and a maximum of 3 attempts.
4. If all attempts fail, the transaction is recorded in the failure breakdown and the scenario continues; the success-rate threshold determines whether the run passes.

This mirrors the strategy recommended for production clients: keep the voter's signature on the inner transaction and let a funded fee-source account absorb fee spikes, so a surge in voting activity does not cause votes to be dropped.
=======

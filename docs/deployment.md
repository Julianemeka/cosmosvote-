# Deployment Scripts

| Script | Target | Notes |
|--------|--------|-------|
| `deploy_testnet.sh` | Stellar testnet | Supports `DRY_RUN=1` for CI validation |
| `deploy_mainnet.sh` | Stellar mainnet | Requires interactive confirmation; irreversible |
| `deploy.sh` | local / testnet | General-purpose; set `NETWORK=testnet` for testnet |

---

## Required Inputs

All scripts read configuration from environment variables or a `.env` file at the project root.

| Variable | Required | Default | Description |
|----------|----------|---------|-------------|
| `STELLAR_SECRET_KEY` | Yes | — | Stellar secret key (`S...`, 56 chars) |
| `INITIAL_TOKEN_SUPPLY` | No | `1000000000` | Tokens minted to admin on init |
| `TOKEN_NAME` | No | `CosmosVote` | Human-readable token name |
| `TOKEN_SYMBOL` | No | `VOTE` | Ticker symbol |
| `TOKEN_DECIMALS` | No | `7` | Decimal places (7 is standard for Stellar) |
| `MIN_PROPOSAL_BALANCE` | No | `0` | Minimum token balance to create a proposal |
| `PROPOSAL_COOLDOWN` | No | `0` | Seconds between proposals per address |
| `RESTRICT_ADMIN_VOTE` | No | `false` | Prevent admin from voting on own proposals |

---

## Testnet Deployment

```bash
cp .env.example .env
# Edit .env — set STELLAR_SECRET_KEY at minimum

bash scripts/deploy_testnet.sh
```

### Dry Run (validates inputs without network calls)

```bash
DRY_RUN=1 bash scripts/deploy_testnet.sh
```

The dry-run mode checks:
- All required variables are present
- Numeric variables contain only digits
- `RESTRICT_ADMIN_VOTE` is `true` or `false`
- `STELLAR_SECRET_KEY` matches the Stellar secret key format

---

## Mainnet Deployment

```bash
bash scripts/deploy_mainnet.sh
```

You will be prompted to type `deploy mainnet` to confirm. Mainnet transactions are irreversible — review all parameters before running.

---

## Mainnet Deployment Walkthrough

A step-by-step guide for first-time mainnet deployers. Follow the steps in
order — each one builds on the previous. Mainnet transactions are
**irreversible**, so do not skip the pre-flight checklist.

### 1. Pre-flight checklist

Complete every item before touching mainnet:

- [ ] **Audit complete** — the contract code has been audited and the audit
      findings are resolved.
- [ ] **Testnet validated** — the same commit has been deployed and exercised
      end-to-end on testnet, including proposal creation and voting.
- [ ] **Integration tests pass** — `make test-integration` is green locally and
      the `testnet-gate` required check is passing on the deployment branch.
- [ ] **`.env` configured** — `.env` exists at the project root with
      `STELLAR_SECRET_KEY` set to the mainnet admin key and all optional
      variables (`INITIAL_TOKEN_SUPPLY`, `TOKEN_NAME`, `TOKEN_SYMBOL`,
      `TOKEN_DECIMALS`, `MIN_PROPOSAL_BALANCE`, `PROPOSAL_COOLDOWN`,
      `RESTRICT_ADMIN_VOTE`) reviewed and set to their intended production
      values.
- [ ] **Sufficient XLM** — the admin account holds enough XLM to cover
      transaction fees **and** the contract storage reserve (see
      [Funding the account](#3-fund-the-account-with-xlm)).
- [ ] **`config/mainnet.toml` reviewed** — the RPC URL and network passphrase
      match the values below:

      | Setting | Value |
      |---------|-------|
      | RPC URL | `https://mainnet.stellar.validationcloud.io/v1/<your-api-key>` (or any mainnet Soroban RPC provider) |
      | Network passphrase | `Public Global Stellar Network ; September 2015` |
      | Network | `mainnet` |

      Confirm the passphrase in `config/mainnet.toml` is exactly
      `Public Global Stellar Network ; September 2015` — a testnet passphrase
      here will cause every transaction to be rejected.
- [ ] **Dry run passes** — `DRY_RUN=1 bash scripts/deploy_testnet.sh` succeeds
      with the same `.env` values (validates variable formats without network
      calls).
- [ ] **Deployer is ready to confirm** — you will be prompted to type
      `deploy mainnet`; make sure the person running the script is authorised
      to do so.

### 2. Set up the Stellar account

The deployer account is the **admin** account: it pays fees, deploys the
contracts, and receives the initial token supply on initialization.

1. **Create or derive the admin key pair.** If you already have a mainnet
   account, export its secret key. Otherwise generate a new key pair:

   ```bash
   stellar keys generate admin --network mainnet
   stellar keys address admin   # prints the public key (G...)
   ```

   To use an existing key, import it instead:

   ```bash
   stellar keys add admin --secret-key
   ```

   The secret key starts with `S` and is 56 characters long. Store it only in
   `.env` (never commit `.env`) and in your team's secret manager.

2. **Record the public key.** You will need the `G...` address for funding and
   for post-deployment verification:

   ```bash
   export ADMIN_ADDRESS=$(stellar keys address admin)
   echo "$ADMIN_ADDRESS"
   ```

3. **Put the secret key in `.env`:**

   ```bash
   # .env
   STELLAR_SECRET_KEY=S...   # the 56-char secret key for the admin account
   ```

### 3. Fund the account with XLM

A brand-new Stellar account does not exist on the ledger until it is funded
with the minimum reserve (currently 1 XLM) plus enough to cover contract
storage and fees.

- **New account:** send XLM from an exchange or another funded wallet to the
  `G...` address printed above. For a first mainnet deploy, fund at least
  **50 XLM** — contract storage reserves for two contracts plus deployment
  and initialization fees typically consume a few XLM, and the buffer avoids
  running out mid-deploy.
- **Existing account:** check the balance and top up if needed:

  ```bash
  stellar account balance --account "$ADMIN_ADDRESS" --network mainnet
  ```

Verify the account is funded before continuing:

```bash
curl -s "https://horizon.stellar.org/accounts/$ADMIN_ADDRESS" | jq '.balances'
```

If this returns a 404, the account has not been funded yet — wait for the
funding transaction to confirm and retry.

### 4. Build the contracts

Build optimized WASM artifacts for the token and governance contracts:

```bash
cargo build --release --target wasm32-unknown-unknown
```

The artifacts are written to:

- `target/wasm32-unknown-unknown/release/cosmos_vote_token.wasm`
- `target/wasm32-unknown-unknown/release/cosmos_vote_governance.wasm`

Confirm both files exist before deploying:

```bash
ls -lh target/wasm32-unknown-unknown/release/*.wasm
```

### 5. Deploy the contracts

`scripts/deploy_mainnet.sh` wraps the steps below. You can run the script
directly (recommended) or execute the commands manually.

**Option A — run the script:**

```bash
bash scripts/deploy_mainnet.sh
```

The script validates `.env`, builds the WASM artifacts, deploys the token and
governance contracts, initializes the governance contract, and prints the
deployed contract IDs. When prompted, type exactly:

```text
deploy mainnet
```

Anything else aborts the deployment without sending a transaction.

**Option B — run the commands manually:**

```bash
# Deploy the token contract
TOKEN_ID=$(stellar contract deploy \
  --wasm target/wasm32-unknown-unknown/release/cosmos_vote_token.wasm \
  --source "$STELLAR_SECRET_KEY" \
  --network mainnet)

# Deploy the governance contract
GOV_ID=$(stellar contract deploy \
  --wasm target/wasm32-unknown-unknown/release/cosmos_vote_governance.wasm \
  --source "$STELLAR_SECRET_KEY" \
  --network mainnet)

echo "TOKEN_ID=$TOKEN_ID"
echo "GOV_ID=$GOV_ID"
```

Record both contract IDs — they are required for initialization and
verification.

### 6. Initialize the governance contract

Initialize the governance contract with the token contract ID and the
configuration from `.env`:

```bash
stellar contract invoke \
  --id "$GOV_ID" \
  --source "$STELLAR_SECRET_KEY" \
  --network mainnet \
  -- initialize \
  --admin "$ADMIN_ADDRESS" \
  --token "$TOKEN_ID" \
  --initial_supply "$INITIAL_TOKEN_SUPPLY" \
  --min_proposal_balance "$MIN_PROPOSAL_BALANCE" \
  --proposal_cooldown "$PROPOSAL_COOLDOWN" \
  --restrict_admin_vote "$RESTRICT_ADMIN_VOTE"
```

`initialize` can only be called once. If it fails, fix the cause and retry
before any other transaction is sent to the governance contract.

### 7. Verify the deployment

1. **Check the contract instances exist on-chain:**

   ```bash
   stellar contract info --id "$TOKEN_ID" --network mainnet
   stellar contract info --id "$GOV_ID" --network mainnet
   ```

2. **Confirm the admin received the initial supply:**

   ```bash
   stellar contract invoke \
     --id "$TOKEN_ID" \
     --network mainnet \
     -- balance --id "$ADMIN_ADDRESS"
   ```

   The returned balance should equal `INITIAL_TOKEN_SUPPLY`.

3. **Read back the governance configuration:**

   ```bash
   stellar contract invoke \
     --id "$GOV_ID" \
     --network mainnet \
     -- get_config
   ```

   Verify `admin`, `token`, `min_proposal_balance`, `proposal_cooldown`, and
   `restrict_admin_vote` match the values in `.env`.

4. **Smoke-test a proposal** (optional but recommended): create a proposal
   from the admin account and confirm it is recorded, then cancel or let it
   expire according to your governance rules.

5. **Record the deployment:** commit the contract IDs and the deployed commit
   SHA to your release notes or deployment log.

### Troubleshooting

| Error message | Cause | Resolution |
|---------------|-------|------------|
| `STELLAR_SECRET_KEY is not set` / `Missing required variable` | `.env` missing or the variable is empty | Create `.env` from `.env.example` and set `STELLAR_SECRET_KEY` to the 56-char `S...` key |
| `Invalid secret key format` | Key is truncated, has whitespace, or is a public `G...` key | Re-copy the secret key; it must start with `S` and be exactly 56 characters |
| `account not found` / `Account does not exist` | Admin account has never been funded | Send XLM to the `G...` address and wait for confirmation |
| `insufficient balance` / `tx_insufficient_balance` | Not enough XLM for fees or contract storage reserve | Top up the admin account (at least 50 XLM recommended for a first deploy) |
| `WASM file not found` / `No such file or directory` | Contracts were not built, or the wrong target was used | Run `cargo build --release --target wasm32-unknown-unknown` and confirm the `.wasm` files exist |
| `HostError: Error(Storage, MissingValue)` during `initialize` | Governance contract was not deployed, or `--id` points at the wrong contract | Re-check `GOV_ID` from the deploy step and re-run `initialize` |
| `initialize: already initialized` | `initialize` was already called on this contract | No action needed — verify configuration with `get_config` instead of re-initializing |
| `Transaction failed: op_bad_auth` | The `--source` key is not the admin account, or the network passphrase is wrong | Confirm `STELLAR_SECRET_KEY` matches the admin address and `config/mainnet.toml` uses the mainnet passphrase |
| `tx_too_late` / `tx_bad_seq` | Clock skew or a concurrent transaction from the same account | Wait a few seconds and retry; ensure no other process is using the admin key |
| `Confirmation failed` / script exits after prompt | The confirmation text was not exactly `deploy mainnet` | Re-run the script and type `deploy mainnet` exactly |

---

## CI Validation

The [Deploy Script Validation](.github/workflows/deploy-validation.yml) workflow runs automatically on every PR that modifies a deploy script:

1. **ShellCheck** — static analysis for syntax and common shell bugs (`-S warning`)
2. **Testnet dry run** — executes `deploy_testnet.sh` with `DRY_RUN=1` and stub credentials
3. **Mainnet syntax check** — `bash -n deploy_mainnet.sh` (no execution, no network calls)

---

## Testnet Deployment Gate

Testnet deployments are gated on integration tests. The
[Testnet Gate](.github/workflows/testnet-gate.yml) workflow runs
`make test-integration` and **must pass before any testnet deployment is
allowed**. If the integration suite fails, the deployment is blocked and a
notification is sent to the team webhook.

### How the gate works

1. The `testnet-gate.yml` workflow runs `make test-integration` on every push
   and pull request targeting the deployment branch.
2. The workflow exposes a single required status check named
   **`testnet-gate`**.
3. Deployment jobs (and any manual `deploy_testnet.sh` run in CI) declare
   `needs: testnet-gate`, so they cannot start until the integration tests pass.
4. On failure, the workflow posts a message to the team webhook
   (`TEAM_WEBHOOK_URL` repository secret) so the team is alerted immediately.

### Enforcing the gate as a required status check

The gate is only authoritative when it is configured as a **required status
check** on the deployment branch via branch protection. Configure it once in
the repository settings:

1. Go to **Settings → Branches → Branch protection rules**.
2. Add (or edit) a rule for the deployment branch (e.g. `main`).
3. Enable **Require status checks to pass before merging**.
4. Search for and select **`testnet-gate`** as a required check.
5. Enable **Require branches to be up to date before merging** so the gate runs
   against the latest code.
6. Save the rule.

Once configured, merges to the deployment branch — and therefore testnet
deployments — are blocked until `make test-integration` passes.

### Webhook notifications

Set the `TEAM_WEBHOOK_URL` repository secret (**Settings → Secrets and
variables → Actions**) to the team webhook endpoint. When the gate fails, the
workflow sends a notification containing the failing run URL so the team can
investigate before retrying the deployment.

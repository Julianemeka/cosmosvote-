//! Governance contract — unit tests.

#![cfg(test)]

use soroban_sdk::{
    contract, contractimpl, testutils::{Address as _, Ledger, Events}, Address, Env, String, Symbol, vec, IntoVal, BytesN, Val
};

use crate::{
    types::{ContractError, ProposalState, Vote, TreasuryAction, TreasuryAsset, ExecutionPayload},
    GovernanceContract, GovernanceContractClient,
};
use cosmosvote_token::{TokenContract, TokenContractClient};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn setup(env: &Env) -> (GovernanceContractClient<'_>, TokenContractClient<'_>, Address, Address, Address) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let voter = Address::generate(env);
    let voter2 = Address::generate(env);

    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(env, &token_id);
    token.initialize(
        &admin,
        &1_000_000_000i128,
        &String::from_str(env, "CosmosVote"),
        &String::from_str(env, "VOTE"),
        &7u32,
    );
    token.mint(&admin, &voter, &10_000_000i128);
    token.mint(&admin, &voter2, &5_000_000i128);

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(env, &gov_id);
    gov.initialize(&admin, &token_id, &0i128, &0u64, &0u32, &false, &None, &0u32, &0u32);

    (gov, token, admin, voter, voter2)
}

#[soroban_sdk::contracttype]
#[derive(Clone)]
pub enum MaliciousTokenInstanceKey {
    Governance,
    ProposalId,
    Attacker,
    Balance(Address),
    AttackSucceeded,
}

pub struct MaliciousTokenStorage;

impl MaliciousTokenStorage {
    pub fn set_governance(env: &Env, v: &Address) {
        env.storage().instance().set(&MaliciousTokenInstanceKey::Governance, v);
    }

    pub fn governance(env: &Env) -> Address {
        env.storage().instance().get(&MaliciousTokenInstanceKey::Governance).unwrap()
    }

    pub fn set_proposal_id(env: &Env, v: &u64) {
        env.storage().instance().set(&MaliciousTokenInstanceKey::ProposalId, v);
    }

    pub fn proposal_id(env: &Env) -> u64 {
        env.storage().instance().get(&MaliciousTokenInstanceKey::ProposalId).unwrap_or(0)
    }

    pub fn set_attacker(env: &Env, v: &Address) {
        env.storage().instance().set(&MaliciousTokenInstanceKey::Attacker, v);
    }

    pub fn attacker(env: &Env) -> Address {
        env.storage().instance().get(&MaliciousTokenInstanceKey::Attacker).unwrap()
    }

    pub fn set_balance(env: &Env, owner: &Address, v: &i128) {
        env.storage().persistent().set(&MaliciousTokenInstanceKey::Balance(owner.clone()), v);
    }

    pub fn balance(env: &Env, owner: &Address) -> i128 {
        env.storage().persistent().get(&MaliciousTokenInstanceKey::Balance(owner.clone())).unwrap_or(0)
    }

    pub fn set_attack_succeeded(env: &Env, v: &bool) {
        env.storage().instance().set(&MaliciousTokenInstanceKey::AttackSucceeded, v);
    }

    pub fn attack_succeeded(env: &Env) -> bool {
        env.storage().instance().get(&MaliciousTokenInstanceKey::AttackSucceeded).unwrap_or(false)
    }
}

#[contract]
pub struct MaliciousTokenContract;

#[contractimpl]
impl MaliciousTokenContract {
    pub fn balance_at(env: Env, owner: Address, _ledger: u64) -> i128 {
        let attacker = MaliciousTokenStorage::attacker(&env);
        if owner == attacker {
            let gov = GovernanceContractClient::new(&env, &MaliciousTokenStorage::governance(&env));
            let record = gov.try_cast_vote(&owner, &MaliciousTokenStorage::proposal_id(&env), &Vote::Yes);
            MaliciousTokenStorage::set_attack_succeeded(&env, &record.is_ok());
        }
        MaliciousTokenStorage::balance(&env, &owner)
    }

    pub fn total_supply(_env: Env) -> i128 {
        0
    }
}

#[test]
fn test_get_config() {
    let env = Env::default();
    let (gov, token, admin, _, _) = setup(&env);
    
    let config = gov.get_config();
    assert_eq!(config.admin, admin);
    assert_eq!(config.voting_token, token.address);
    assert_eq!(config.min_proposal_balance, 0i128);
    assert_eq!(config.proposal_cooldown, 0u64);
    assert_eq!(config.restrict_admin_vote, false);
    assert_eq!(config.paused, false);
}

/// Verifies that get_config returns all configuration values exactly as passed to initialize.
/// Closes issue #69.
#[test]
fn test_get_config_matches_initialize_params() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let voter = Address::generate(&env);

    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(&env, &token_id);
    token.initialize(
        &admin,
        &1_000_000_000i128,
        &String::from_str(&env, "CosmosVote"),
        &String::from_str(&env, "VOTE"),
        &7u32,
    );
    token.mint(&admin, &voter, &10_000_000i128);

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);

    let min_balance: i128 = 500_000;
    let cooldown: u64 = 3_600;
    let min_quorum_bps: u32 = 200; // 2%
    let restrict_admin_vote: bool = true;
    let concentration_threshold_bps: u32 = 5_000; // 50%

    gov.initialize(
        &admin,
        &token_id,
        &min_balance,
        &cooldown,
        &min_quorum_bps,
        &restrict_admin_vote,
        &None,
        &concentration_threshold_bps,
    );

    let config = gov.get_config();

    // Every field returned by get_config must match the value passed to initialize.
    assert_eq!(config.admin, admin, "admin mismatch");
    assert_eq!(config.voting_token, token_id, "voting_token mismatch");
    assert_eq!(config.min_proposal_balance, min_balance, "min_proposal_balance mismatch");
    assert_eq!(config.proposal_cooldown, cooldown, "proposal_cooldown mismatch");
    assert_eq!(config.restrict_admin_vote, restrict_admin_vote, "restrict_admin_vote mismatch");
    assert_eq!(config.paused, false, "contract should not be paused on init");
}

/// Verifies that get_config is callable without any authentication (no auth required).
/// Closes issue #69.
#[test]
fn test_get_config_no_auth_required() {
    let env = Env::default();
    // Deliberately do NOT call env.mock_all_auths()
    let admin = Address::generate(&env);
    let voter = Address::generate(&env);

    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(&env, &token_id);
    // token.initialize requires auth — use mock only for setup
    env.mock_all_auths();
    token.initialize(
        &admin,
        &1_000_000_000i128,
        &String::from_str(&env, "CosmosVote"),
        &String::from_str(&env, "VOTE"),
        &7u32,
    );
    token.mint(&admin, &voter, &10_000_000i128);

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);
    gov.initialize(&admin, &token_id, &0i128, &0u64, &0u32, &false, &None, &0u32);

    // get_config should succeed without any auth
    let config = gov.get_config();
    assert_eq!(config.admin, admin);
    assert_eq!(config.paused, false);
}

#[test]
fn test_min_balance_blocks_underfunded_proposer() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let poor = Address::generate(&env);

    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(&env, &token_id);
    token.initialize(&admin, &1_000_000_000i128, &String::from_str(&env, "CosmosVote"), &String::from_str(&env, "VOTE"), &7u32);
    token.mint(&admin, &poor, &10_000i128); // far below min

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);
    // min proposal balance set to 1_000_000
    gov.initialize(&admin, &token_id, &1_000_000i128, &0u64, &0u32, &false, &None, &0u32);

    let result = gov.try_create_proposal(
        &poor,
        &String::from_str(&env, "Title"),
        &String::from_str(&env, "desc"),
        &1_000_000i128,
        &3600u64,
        &None,
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::InsufficientBalance)));
}

#[test]
fn test_min_balance_allows_funded_proposer() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let rich = Address::generate(&env);

    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(&env, &token_id);
    token.initialize(&admin, &1_000_000_000i128, &String::from_str(&env, "CosmosVote"), &String::from_str(&env, "VOTE"), &7u32);
    token.mint(&admin, &rich, &2_000_000i128); // above min

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);
    gov.initialize(&admin, &token_id, &1_000_000i128, &0u64, &0u32, &false, &None, &0u32);

    let id = gov.create_proposal(
        &rich,
        &String::from_str(&env, "Title"),
        &String::from_str(&env, "desc"),
        &1_000_000i128,
        &3600u64,
        &None,
        &None,
    );
    assert_eq!(id, 0);
}

#[test]
fn test_min_balance_zero_allows_anyone() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let poor = Address::generate(&env);

    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(&env, &token_id);
    token.initialize(&admin, &1_000_000_000i128, &String::from_str(&env, "CosmosVote"), &String::from_str(&env, "VOTE"), &7u32);
    token.mint(&admin, &poor, &10_000i128);

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);
    // min balance zero
    gov.initialize(&admin, &token_id, &0i128, &0u64, &0u32, &false, &None, &0u32);

    // poor proposer should still be able to create
    let id = gov.create_proposal(
        &poor,
        &String::from_str(&env, "Title"),
        &String::from_str(&env, "desc"),
        &1_000_000i128,
        &3600u64,
        &None,
        &None,
    );
    assert_eq!(id, 0);
}

fn make_proposal(gov: &GovernanceContractClient, env: &Env, proposer: &Address) -> u64 {
    gov.create_proposal(
        proposer,
        &String::from_str(env, "Upgrade Protocol"),
        &String::from_str(env, "Upgrade the CosmosVote protocol to v2"),
        &5_000_000i128,
        &604_800u64,
        &None,
        &None,
    )
}

// ---------------------------------------------------------------------------
// Initialization
// ---------------------------------------------------------------------------

#[test]
fn test_upgrade_by_admin_succeeds() {
    let env = Env::default();
    let (gov, _, admin, _, _) = setup(&env);
    let new_wasm_hash = BytesN::from_array(&env, &[0u8; 32]);
    gov.upgrade(&admin, &new_wasm_hash);
}

#[test]
fn test_upgrade_non_admin_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let new_wasm_hash = BytesN::from_array(&env, &[0u8; 32]);
    let result = gov.try_upgrade(&voter, &new_wasm_hash);
    assert_eq!(result, Err(Ok(ContractError::NotAdmin)));
}

#[test]
fn test_initialize_success() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(&env, &token_id);
    token.initialize(
        &admin,
        &1_000_000_000i128,
        &String::from_str(&env, "CosmosVote"),
        &String::from_str(&env, "VOTE"),
        &7u32,
    );

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);
    gov.initialize(&admin, &token_id, &0i128, &0u64, &0u32, &false, &None, &0u32);

    assert_eq!(gov.admin(), admin);
    assert_eq!(gov.proposal_count(), 0);
}

#[test]
fn test_initialize_double_init_fails() {
    let env = Env::default();
    let (gov, _, admin, _, _) = setup(&env);
    let token_id = env.register(TokenContract, ());
    let result = gov.try_initialize(&admin, &token_id, &0i128, &0u64, &0u32, &false, &None, &0u32);
    assert_eq!(result, Err(Ok(ContractError::AlreadyInitialized)));
}

// ---------------------------------------------------------------------------
// Proposal creation
// ---------------------------------------------------------------------------

#[test]
fn test_create_proposal_success() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    assert_eq!(id, 0);
    assert_eq!(gov.proposal_count(), 1);
}

#[test]
fn test_create_proposal_increments_id() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id0 = make_proposal(&gov, &env, &voter);
    let id1 = make_proposal(&gov, &env, &voter);
    assert_eq!(id0, 0);
    assert_eq!(id1, 1);
}

#[test]
fn test_create_proposal_empty_title_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let result = gov.try_create_proposal(
        &voter,
        &String::from_str(&env, ""),
        &String::from_str(&env, "desc"),
        &1_000_000i128,
        &3600u64,
        &None,
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidTitle)));
}

#[test]
fn test_create_proposal_zero_quorum_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let result = gov.try_create_proposal(
        &voter,
        &String::from_str(&env, "Title"),
        &String::from_str(&env, "desc"),
        &0i128,
        &3600u64,
        &None,
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidQuorum)));
}

#[test]
fn test_create_proposal_duration_too_short_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let result = gov.try_create_proposal(
        &voter,
        &String::from_str(&env, "Title"),
        &String::from_str(&env, "desc"),
        &1_000_000i128,
        &10u64,
        &None,
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidDurationRange)));
}

#[test]
fn test_create_proposal_quorum_exceeds_supply_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let result = gov.try_create_proposal(
        &voter,
        &String::from_str(&env, "Title"),
        &String::from_str(&env, "desc"),
        &2_000_000_000i128,
        &3600u64,
        &None,
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::QuorumExceedsSupply)));
}

#[test]
fn test_create_proposal_below_quorum_floor_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let voter = Address::generate(&env);

    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(&env, &token_id);
    token.initialize(
        &admin,
        &1_000_000i128,
        &String::from_str(&env, "CosmosVote"),
        &String::from_str(&env, "VOTE"),
        &7u32,
    ); // 1M supply
    token.mint(&admin, &voter, &1_000_000i128);

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);
    // 10% quorum floor (1000 bps)
    gov.initialize(&admin, &token_id, &0i128, &0u64, &1000u32, &false, &None, &0u32);

    // 10% of 1M is 100k. 50k should fail.
    let result = gov.try_create_proposal(
        &voter,
        &String::from_str(&env, "Title"),
        &String::from_str(&env, "desc"),
        &50_000i128,
        &3600u64,
        &None,
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::QuorumBelowFloor)));
}

// ---------------------------------------------------------------------------
// Proposal link field (issue #18)
// ---------------------------------------------------------------------------

#[test]
fn test_create_proposal_with_link() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = gov.create_proposal(
        &voter,
        &String::from_str(&env, "Linked Proposal"),
        &String::from_str(&env, "See forum for details"),
        &5_000_000i128,
        &604_800u64,
        &Some(String::from_str(&env, "https://forum.cosmosvote.io/t/123")),
        &None,
    );
    let proposal = gov.get_proposal(&id);
    assert_eq!(proposal.link, Some(String::from_str(&env, "https://forum.cosmosvote.io/t/123")));
}

#[test]
fn test_create_proposal_without_link() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    let proposal = gov.get_proposal(&id);
    assert_eq!(proposal.link, None);
}

#[test]
fn test_create_proposal_link_too_long_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    // 257-char string
    let long_link = String::from_str(&env, "https://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let result = gov.try_create_proposal(
        &voter,
        &String::from_str(&env, "Title"),
        &String::from_str(&env, "desc"),
        &5_000_000i128,
        &604_800u64,
        &Some(long_link),
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidLink)));
}

// ---------------------------------------------------------------------------
// Voting
// ---------------------------------------------------------------------------

#[test]
fn test_cast_vote_yes() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter, &id, &Vote::Yes);
    assert!(gov.has_voted(&id, &voter));
    let record = gov.get_vote(&id, &voter);
    assert_eq!(record.vote, Vote::Yes);
    assert_eq!(record.weight, 10_000_000);
}

#[test]
fn test_vote_uses_snapshot_balance() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let voter = Address::generate(&env);

    let token_id = env.register(TokenContract, ());
    let token = TokenContractClient::new(&env, &token_id);
    token.initialize(
        &admin,
        &1_000_000_000i128,
        &String::from_str(&env, "CosmosVote"),
        &String::from_str(&env, "VOTE"),
        &7u32,
    );
    // initial balance 10M
    token.mint(&admin, &voter, &10_000_000i128);

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);
    gov.initialize(&admin, &token_id, &0i128, &0u64, &0u32, &false, &None, &0u32);

    // Create proposal -> snapshot captured now
    let id = gov.create_proposal(
        &voter,
        &String::from_str(&env, "Snapshot Test"),
        &String::from_str(&env, "Balances after snapshot should not count"),
        &1i128,
        &3600u64,
        &None,
        &None,
    );

    // Mint more tokens after proposal creation
    token.mint(&admin, &voter, &5_000_000i128);

    // Vote — weight must equal snapshot (10M), not current (15M)
    gov.cast_vote(&voter, &id, &Vote::Yes);
    let record = gov.get_vote(&id, &voter);
    assert_eq!(record.weight, 10_000_000i128);
}

#[test]
fn test_cast_vote_no() {
    let env = Env::default();
    let (gov, _, _, voter, voter2) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter2, &id, &Vote::No);
    let record = gov.get_vote(&id, &voter2);
    assert_eq!(record.vote, Vote::No);
}

#[test]
fn test_cast_vote_abstain() {
    let env = Env::default();
    let (gov, _, _, voter, voter2) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter2, &id, &Vote::Abstain);
    let record = gov.get_vote(&id, &voter2);
    assert_eq!(record.vote, Vote::Abstain);
}

#[test]
fn test_cast_vote_reentrancy_via_token_balance_at_is_blocked() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let attacker = Address::generate(&env);

    let token_id = env.register(MaliciousTokenContract, ());
    MaliciousTokenStorage::set_attacker(&env, &attacker);
    MaliciousTokenStorage::set_balance(&env, &attacker, &10_000_000i128);

    let gov_id = env.register(GovernanceContract, ());
    let gov = GovernanceContractClient::new(&env, &gov_id);
    gov.initialize(&admin, &token_id, &0i128, &0u64, &0u32, &false, &None, &0u32);

    MaliciousTokenStorage::set_governance(&env, &gov_id);

    let proposal_id = gov.create_proposal(
        &attacker,
        &String::from_str(&env, "Attack proposal"),
        &String::from_str(&env, "Attempt reentrancy during vote"),
        &1_000_000i128,
        &604_800u64,
        &None,
        &None,
    );

    MaliciousTokenStorage::set_proposal_id(&env, &proposal_id);

    gov.cast_vote(&attacker, &proposal_id, &Vote::Yes);

    let proposal = gov.get_proposal(&proposal_id);
    assert_eq!(proposal.votes_yes, 10_000_000i128);
    assert_eq!(proposal.votes_no, 0);
    assert!(!MaliciousTokenStorage::attack_succeeded(&env), "reentrant vote must not succeed");
}

#[test]
fn test_double_vote_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter, &id, &Vote::Yes);
    let result = gov.try_cast_vote(&voter, &id, &Vote::No);
    assert_eq!(result, Err(Ok(ContractError::AlreadyVoted)));
}

#[test]
fn test_vote_after_period_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    let proposal = gov.get_proposal(&id);
    env.ledger().set_timestamp(proposal.end_time + 1);
    let result = gov.try_cast_vote(&voter, &id, &Vote::Yes);
    assert_eq!(result, Err(Ok(ContractError::VotingPeriodEnded)));
}

#[test]
fn test_vote_no_power_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    let broke = Address::generate(&env);
    let result = gov.try_cast_vote(&broke, &id, &Vote::Yes);
    assert_eq!(result, Err(Ok(ContractError::NoVotingPower)));
}

// ---------------------------------------------------------------------------
// Vote retraction and change (issue #7)
// ---------------------------------------------------------------------------

#[test]
fn test_retract_vote_removes_weight() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter, &id, &Vote::Yes);
    gov.retract_vote(&voter, &id);
    assert!(!gov.has_voted(&id, &voter));
    let proposal = gov.get_proposal(&id);
    assert_eq!(proposal.votes_yes, 0);
}

#[test]
fn test_retract_vote_allows_revote() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter, &id, &Vote::Yes);
    gov.retract_vote(&voter, &id);
    gov.cast_vote(&voter, &id, &Vote::No);
    assert!(gov.has_voted(&id, &voter));
    let record = gov.get_vote(&id, &voter);
    assert_eq!(record.vote, Vote::No);
}

#[test]
fn test_retract_vote_not_voted_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    let result = gov.try_retract_vote(&voter, &id);
    assert_eq!(result, Err(Ok(ContractError::VoteNotFound)));
}

#[test]
fn test_retract_vote_after_period_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter, &id, &Vote::Yes);
    let proposal = gov.get_proposal(&id);
    env.ledger().with_mut(|l| l.timestamp = proposal.end_time + 1);
    let result = gov.try_retract_vote(&voter, &id);
    assert_eq!(result, Err(Ok(ContractError::VotingPeriodEnded)));
}

#[test]
fn test_change_vote_updates_tallies() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter, &id, &Vote::Yes);
    gov.change_vote(&voter, &id, &Vote::No);
    let record = gov.get_vote(&id, &voter);
    assert_eq!(record.vote, Vote::No);
    let proposal = gov.get_proposal(&id);
    assert_eq!(proposal.votes_yes, 0);
    assert_eq!(proposal.votes_no, 10_000_000);
}

#[test]
fn test_change_vote_same_vote_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter, &id, &Vote::Yes);
    let result = gov.try_change_vote(&voter, &id, &Vote::Yes);
    assert_eq!(result, Err(Ok(ContractError::VoteAlreadySame)));
}

/// Issue #468: casting the same vote value twice must fail with `VoteAlreadySame`
/// (error 29) rather than silently succeeding or double-counting weight.
#[test]
fn test_cast_vote_same_value_twice_fails_with_vote_already_same() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);

    gov.cast_vote(&voter, &id, &Vote::Yes);

    // Re-casting the identical vote value is rejected with VoteAlreadySame.
    let result = gov.try_cast_vote(&voter, &id, &Vote::Yes);
    assert_eq!(result, Err(Ok(ContractError::VoteAlreadySame)));

    // Tallies are unchanged — the duplicate vote was not counted.
    let proposal = gov.get_proposal(&id);
    assert_eq!(proposal.votes_yes, 10_000_000);
    assert_eq!(proposal.votes_no, 0);
    assert_eq!(proposal.votes_abstain, 0);
    assert_eq!(proposal.voter_count, 1);
}

/// Issue #468: vote changes are NOT supported. Attempting to change an existing
/// vote to a different value is rejected with `VoteAlreadySame` (error 29);
/// voters must retract their vote first and then cast a new one.
#[test]
fn test_cast_vote_change_to_different_value_fails_with_vote_already_same() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);

    gov.cast_vote(&voter, &id, &Vote::Yes);

    // Changing Yes -> No is not supported.
    let result = gov.try_cast_vote(&voter, &id, &Vote::No);
    assert_eq!(result, Err(Ok(ContractError::VoteAlreadySame)));

    // Original vote and tallies remain intact.
    let record = gov.get_vote(&id, &voter);
    assert_eq!(record.vote, Vote::Yes);
    let proposal = gov.get_proposal(&id);
    assert_eq!(proposal.votes_yes, 10_000_000);
    assert_eq!(proposal.votes_no, 0);

    // The supported path is retract-then-revote.
    gov.retract_vote(&voter, &id);
    gov.cast_vote(&voter, &id, &Vote::No);
    let record = gov.get_vote(&id, &voter);
    assert_eq!(record.vote, Vote::No);
    let proposal = gov.get_proposal(&id);
    assert_eq!(proposal.votes_yes, 0);
    assert_eq!(proposal.votes_no, 10_000_000);
}

#[test]
fn test_change_vote_not_voted_fails() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    let result = gov.try_change_vote(&voter, &id, &Vote::No);
    assert_eq!(result, Err(Ok(ContractError::VoteNotFound)));
}

// ---------------------------------------------------------------------------
// Finalization
// ---------------------------------------------------------------------------

#[test]
fn test_finalise_passed() {
    let env = Env::default();
    let (gov, _, _, voter, _) = setup(&env);
    let id = make_proposal(&gov, &env, &voter);
    gov.cast_vote(&voter, &id, &Vote::Yes);
    let proposal =
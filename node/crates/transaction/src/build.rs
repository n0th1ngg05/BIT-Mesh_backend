use bitmesh_auth::proofs::{make_h2, make_h3};
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{Address, Hash32, SignedTx, TxBody};

/// Build and sign a transaction. `pool = Some((pool_key, pool_id))` computes H2 for the pool;
/// `None` is central mode, where H2 is 32 zero bytes and ignored [P-27].
pub fn build_tx(
    ks: &dyn KeyStore,
    receiver: Address,
    amount: u64,
    nonce: u64,
    now_ms: u64,
    pool: Option<(&[u8; 32], &Hash32)>,
    rotation_s: u64,
) -> SignedTx {
    let body = TxBody { nonce, timestamp_ms: now_ms, sender: ks.address(), receiver, amount };
    let h3 = make_h3(ks, &body);
    let h2 = match pool {
        Some((pool_key, pool_id)) => make_h2(pool_key, pool_id, &body, rotation_s),
        None => Hash32([0u8; 32]),
    };
    SignedTx { body, h2, h3 }
}

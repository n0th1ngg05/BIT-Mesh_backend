//! Testbench condition layer (master 11.5, 12): delay, jitter, loss, partitions, offline nodes and an unreachable
//! central server, applied around any `Network` and any `CentralLink`. Production never builds these wrappers: both
//! constructors refuse unless told they run in testbench mode.
//!
//! How the conditions are read (master 11.5 gives the JSON, not the semantics; OPEN-056):
//! - `delay_ms` + a random 0..=`jitter_ms` slow every outgoing request, send and publish; replies are part of the same
//!   exchange and are not delayed again.
//! - `loss_pct`: each outgoing message and each inbound event is dropped with that probability (seeded generator). A lost
//!   request or send returns `NetError::Timeout` at once instead of waiting for the real timeout.
//! - `partitions`: nodes listed in different groups cannot exchange anything; a node in no group is unaffected.
//! - `offline_nodes`: such a node sends nothing, receives nothing and cannot reach central; nobody can reach it.
//! - `central_reachable`: the entry for the node's index wins over `"*"`; missing means reachable.
//! - `battery` is data for the runtime (phase 4 task 9), not applied here.
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use bitmesh_contracts::{Address, CentralLink, Envelope, NetError};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::{NetEvent, Network, Topic, TopicControl};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Conditions {
    pub central_reachable: BTreeMap<String, bool>,
    pub delay_ms: u64,
    pub jitter_ms: u64,
    pub loss_pct: u64,
    pub partitions: Vec<Vec<usize>>,
    pub battery: BTreeMap<String, u8>,
    pub offline_nodes: Vec<usize>,
}

impl Conditions {
    pub fn central_ok(&self, node: usize) -> bool {
        self.central_reachable.get(&node.to_string()).or_else(|| self.central_reachable.get("*")).copied().unwrap_or(true)
    }

    pub fn offline(&self, node: usize) -> bool {
        self.offline_nodes.contains(&node)
    }

    pub fn partitioned(&self, a: usize, b: usize) -> bool {
        let group = |n: usize| self.partitions.iter().position(|g| g.contains(&n));
        matches!((group(a), group(b)), (Some(x), Some(y)) if x != y)
    }

    pub fn battery_of(&self, node: usize) -> Option<u8> {
        self.battery.get(&node.to_string()).copied()
    }
}

/// The current conditions, shared between the poller that updates them and the wrappers that read them.
#[derive(Clone, Default)]
pub struct ConditionsHandle(Arc<RwLock<Conditions>>);

impl ConditionsHandle {
    pub fn new(c: Conditions) -> Self {
        ConditionsHandle(Arc::new(RwLock::new(c)))
    }
    pub fn get(&self) -> Conditions {
        self.0.read().expect("conditions lock").clone()
    }
    pub fn set(&self, c: Conditions) {
        *self.0.write().expect("conditions lock") = c;
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConditionError {
    #[error("the condition layer exists only in testbench mode")]
    NotTestbench,
}

struct Shared {
    node: usize,
    handle: ConditionsHandle,
    index_of: RwLock<HashMap<Address, usize>>,
    rng: Mutex<StdRng>,
}

impl Shared {
    fn lost(&self, c: &Conditions) -> bool {
        c.loss_pct > 0 && self.rng.lock().expect("rng lock").random_range(0..100u64) < c.loss_pct.min(100)
    }

    fn delay(&self, c: &Conditions) -> Duration {
        let jitter = if c.jitter_ms > 0 { self.rng.lock().expect("rng lock").random_range(0..=c.jitter_ms) } else { 0 };
        Duration::from_millis(c.delay_ms + jitter)
    }

    fn index(&self, a: &Address) -> Option<usize> {
        self.index_of.read().expect("index lock").get(a).copied()
    }

    /// Whether traffic between this node and `peer` is cut right now.
    fn blocked(&self, c: &Conditions, peer: Option<usize>) -> bool {
        c.offline(self.node) || peer.is_some_and(|p| c.offline(p) || c.partitioned(self.node, p))
    }
}

pub struct ConditionedNetwork<N: Network> {
    inner: Arc<N>,
    shared: Arc<Shared>,
}

impl<N: Network + 'static> ConditionedNetwork<N> {
    /// `testbench` must be true only when `BITMESH_MODE=testbench`; otherwise this refuses.
    pub fn new(testbench: bool, inner: Arc<N>, node_index: usize, handle: ConditionsHandle, seed: u64) -> Result<Self, ConditionError> {
        if !testbench {
            return Err(ConditionError::NotTestbench);
        }
        let shared = Shared { node: node_index, handle, index_of: RwLock::new(HashMap::new()), rng: Mutex::new(StdRng::seed_from_u64(seed)) };
        Ok(ConditionedNetwork { inner, shared: Arc::new(shared) })
    }

    /// Tells the layer which node index an address belongs to (partitions and offline nodes are by index).
    pub fn register_node(&self, address: Address, index: usize) {
        self.shared.index_of.write().expect("index lock").insert(address, index);
    }

    pub fn inner(&self) -> &Arc<N> {
        &self.inner
    }

    async fn gate_out(&self, to: &Address) -> Result<(), NetError> {
        let c = self.shared.handle.get();
        if c.offline(self.shared.node) {
            return Err(NetError::Unreachable("this node is offline (testbench)".into()));
        }
        if self.shared.blocked(&c, self.shared.index(to)) || self.shared.lost(&c) {
            return Err(NetError::Timeout);
        }
        let d = self.shared.delay(&c);
        if !d.is_zero() {
            tokio::time::sleep(d).await;
        }
        Ok(())
    }
}

#[async_trait]
impl<N: Network + 'static> Network for ConditionedNetwork<N> {
    async fn request(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError> {
        self.gate_out(to).await?;
        self.inner.request(to, env).await
    }

    async fn send(&self, to: &Address, env: Envelope) -> Result<(), NetError> {
        self.gate_out(to).await?;
        self.inner.send(to, env).await
    }

    fn publish(&self, topic: Topic, env: Envelope) -> Result<(), NetError> {
        let c = self.shared.handle.get();
        if c.offline(self.shared.node) || self.shared.lost(&c) {
            return Ok(()); // gossip has no acknowledgement: a lost publish is silent
        }
        let d = self.shared.delay(&c);
        if d.is_zero() {
            return self.inner.publish(topic, env);
        }
        let inner = self.inner.clone();
        tokio::spawn(async move {
            tokio::time::sleep(d).await;
            let _ = inner.publish(topic, env);
        });
        Ok(())
    }

    fn session_mac_key(&self, peer: &Address) -> Option<[u8; 32]> {
        self.inner.session_mac_key(peer)
    }

    fn subscribe(&self) -> mpsc::Receiver<NetEvent> {
        let mut upstream = self.inner.subscribe();
        let (tx, rx) = mpsc::channel(4096);
        let shared = self.shared.clone();
        tokio::spawn(async move {
            while let Some(event) = upstream.recv().await {
                let sender = match &event {
                    NetEvent::Gossip { env, .. } => Some(env.sender),
                    NetEvent::Request { from, .. } => Some(*from),
                    _ => None,
                };
                if let Some(sender) = sender {
                    let c = shared.handle.get();
                    if shared.blocked(&c, shared.index(&sender)) || shared.lost(&c) {
                        continue;
                    }
                }
                if tx.send(event).await.is_err() {
                    return;
                }
            }
        });
        rx
    }
}

impl<N: Network + TopicControl + 'static> TopicControl for ConditionedNetwork<N> {
    fn join_topic(&self, topic: Topic) {
        self.inner.join_topic(topic);
    }
    fn leave_topic(&self, topic: Topic) {
        self.inner.leave_topic(topic);
    }
}

pub struct ConditionedCentral<C: CentralLink> {
    inner: Arc<C>,
    node: usize,
    handle: ConditionsHandle,
}

impl<C: CentralLink> ConditionedCentral<C> {
    pub fn new(testbench: bool, inner: Arc<C>, node_index: usize, handle: ConditionsHandle) -> Result<Self, ConditionError> {
        if !testbench {
            return Err(ConditionError::NotTestbench);
        }
        Ok(ConditionedCentral { inner, node: node_index, handle })
    }

    fn check(&self) -> Result<(), NetError> {
        let c = self.handle.get();
        if c.offline(self.node) || !c.central_ok(self.node) {
            return Err(NetError::Unreachable("central is unreachable for this node (testbench)".into()));
        }
        Ok(())
    }
}

#[async_trait]
impl<C: CentralLink> CentralLink for ConditionedCentral<C> {
    async fn health(&self) -> Result<u32, NetError> {
        self.check()?;
        self.inner.health().await
    }

    async fn call(&self, env: Envelope) -> Result<Envelope, NetError> {
        self.check()?;
        self.inner.call(env).await
    }
}

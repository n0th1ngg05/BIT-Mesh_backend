//! An in-memory `Network` for tests and the in-process testbench: nodes find each other by address through a shared
//! `MemHub`, requests are answered by whatever the other node does with its `NetEvent::Request`, and gossip goes to
//! every node that joined the topic (never back to the sender, like gossipsub). Nothing here is used in production.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bitmesh_contracts::{sha256, Address, Envelope, NetError};
use tokio::sync::mpsc;

use crate::{NetEvent, Network, ReplyHandle, Topic, TopicControl};

struct Peer {
    tx: mpsc::Sender<NetEvent>,
    topics: HashSet<Topic>,
}

#[derive(Default, Clone)]
pub struct MemHub {
    peers: Arc<Mutex<HashMap<Address, Peer>>>,
}

impl MemHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a node. It is on the discovery topic from the start, like `Libp2pNetwork`.
    pub fn join(&self, me: Address) -> MemNetwork {
        let (tx, rx) = mpsc::channel(4096);
        let mut topics = HashSet::new();
        topics.insert(Topic::Discovery);
        self.peers.lock().expect("hub lock").insert(me, Peer { tx, topics });
        MemNetwork { me, hub: self.clone(), rx: Mutex::new(Some(rx)), timeout: Duration::from_secs(3) }
    }

    /// A node that left: its address no longer answers.
    pub fn remove(&self, address: &Address) {
        self.peers.lock().expect("hub lock").remove(address);
    }
}

pub struct MemNetwork {
    me: Address,
    hub: MemHub,
    rx: Mutex<Option<mpsc::Receiver<NetEvent>>>,
    timeout: Duration,
}

impl MemNetwork {
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    async fn round_trip(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError> {
        let tx = {
            let peers = self.hub.peers.lock().expect("hub lock");
            peers.get(to).map(|p| p.tx.clone()).ok_or_else(|| NetError::Unreachable(format!("{to:?} is not on the hub")))?
        };
        let (reply, rx) = ReplyHandle::new();
        tx.send(NetEvent::Request { from: self.me, env, reply }).await.map_err(|_| NetError::Closed)?;
        match tokio::time::timeout(self.timeout, rx).await {
            Ok(Ok(envs)) => Ok(envs),
            Ok(Err(_)) => Err(NetError::Closed),
            Err(_) => Err(NetError::Timeout),
        }
    }
}

#[async_trait]
impl Network for MemNetwork {
    async fn request(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError> {
        self.round_trip(to, env).await
    }

    async fn send(&self, to: &Address, env: Envelope) -> Result<(), NetError> {
        for reply in self.round_trip(to, env).await? {
            if reply.msg_type().ok() == Some(bitmesh_contracts::MsgType::ErrorMsg) {
                use ssz::Decode;
                let err = bitmesh_contracts::ErrorMsg::from_ssz_bytes(reply.payload.as_slice())
                    .map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
                if err.code != 0 {
                    return Err(NetError::Refused(format!("peer error {}", err.code)));
                }
            }
        }
        Ok(())
    }

    fn publish(&self, topic: Topic, env: Envelope) -> Result<(), NetError> {
        let targets: Vec<mpsc::Sender<NetEvent>> = {
            let peers = self.hub.peers.lock().expect("hub lock");
            peers.iter().filter(|(a, p)| **a != self.me && p.topics.contains(&topic)).map(|(_, p)| p.tx.clone()).collect()
        };
        for tx in targets {
            let _ = tx.try_send(NetEvent::Gossip { topic: topic.clone(), env: env.clone() });
        }
        Ok(())
    }

    /// A key both sides compute the same way (test stand-in for the channel's `mac_key`).
    fn session_mac_key(&self, peer: &Address) -> Option<[u8; 32]> {
        let (a, b) = if self.me < *peer { (self.me, *peer) } else { (*peer, self.me) };
        let mut bytes = b"mem-session".to_vec();
        bytes.extend_from_slice(&a.0);
        bytes.extend_from_slice(&b.0);
        Some(sha256(&bytes).0)
    }

    /// Can be taken once.
    fn subscribe(&self) -> mpsc::Receiver<NetEvent> {
        self.rx.lock().expect("rx lock").take().expect("MemNetwork::subscribe can be called once")
    }
}

impl TopicControl for MemNetwork {
    fn join_topic(&self, topic: Topic) {
        if let Some(p) = self.hub.peers.lock().expect("hub lock").get_mut(&self.me) {
            p.topics.insert(topic);
        }
    }
    fn leave_topic(&self, topic: Topic) {
        if let Some(p) = self.hub.peers.lock().expect("hub lock").get_mut(&self.me) {
            p.topics.remove(&topic);
        }
    }
}

// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use crate::algorithm_instance::AlgorithmInstanceId;
use crate::trading::order::{Order, OrderId};
use serde::{Deserialize, Serialize};

/// Represents an action to be taken by the broker adapter.
///
/// Serializable because a pause can land between an action being submitted and the broker's next
/// `update` accepting it; the actions still waiting are part of what a paused run persists.
///
/// # There is no amend
///
/// These three are the whole vocabulary: an order can be created, withdrawn, or unwound, and nothing
/// can be *changed*. **Moving a resting order therefore means cancelling it and submitting another**,
/// which costs one decision row and two order rows every time, and gives the replacement a new
/// [`OrderId`] and a new place at the back of the queue.
///
/// This is accepted rather than overlooked, and the next person who wants a trailing stop should find
/// the reasoning here rather than rediscover it. What makes it liveable is that a strategy which
/// recomputes a level every candle must decide when a move is *worth* two orders — a ratchet, or a
/// threshold the level must clear before the resting order is replaced. A strategy that replaces
/// unconditionally writes more journal than the run has candles, for level changes too small to alter
/// which candle triggers the order.
///
/// One property makes the pattern safe, and it is a property of the *broker*, not of this type: a
/// batch of actions is worked in the order it was submitted, so a cancel emitted before a submit
/// releases its collateral before the replacement asks to freeze it. Were it otherwise, a trailing
/// stop on a full position would reject its own replacement for insufficient funds every time it
/// moved. Emit the cancel first.
// `SubmitOrder` is far larger than the other two. Boxing its `Order` would change every place an
// action is built or matched, here, in the engine and in every plugin, to save memory on a handful
// of short-lived values per candle.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Submit a new order to the broker.
    SubmitOrder { initiator: AlgorithmInstanceId, order: Order },

    /// Cancel an existing pending order. Any frozen collateral associated with the order
    /// will be unfrozen upon successful cancellation.
    CancelOrder { initiator: AlgorithmInstanceId, order_id: OrderId },

    /// Close an existing and open order, absorbing any resulting losses or gains.
    CloseOrder { initiator: AlgorithmInstanceId, order_id: OrderId },
}

impl Action {
    pub fn set_initiator(&mut self, new_initiator: AlgorithmInstanceId) {
        match self {
            Action::SubmitOrder { initiator, .. } => *initiator = new_initiator,
            Action::CancelOrder { initiator, .. } => *initiator = new_initiator,
            Action::CloseOrder { initiator, .. } => *initiator = new_initiator,
        }
    }

    pub fn initiator(&self) -> &AlgorithmInstanceId {
        match self {
            Action::SubmitOrder { initiator, .. } => initiator,
            Action::CancelOrder { initiator, .. } => initiator,
            Action::CloseOrder { initiator, .. } => initiator,
        }
    }
}

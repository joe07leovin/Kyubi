//! The requests a read-only client may send (ADR 0008, "Read only").

use super::proxy::Request;

/// Every service a read-only client may call.
pub const SERVICES: &[&str] = &[
    "GetEndpointsRequest",
    "CreateSessionRequest",
    "ActivateSessionRequest",
    "CloseSessionRequest",
    "BrowseRequest",
    "BrowseNextRequest",
    "ReadRequest",
    "HistoryReadRequest",
    "TranslateBrowsePathsToNodeIdsRequest",
    "CreateSubscriptionRequest",
    "ModifySubscriptionRequest",
    "DeleteSubscriptionsRequest",
    "SetPublishingModeRequest",
    "PublishRequest",
    "RepublishRequest",
    "CreateMonitoredItemsRequest",
    "ModifyMonitoredItemsRequest",
    "DeleteMonitoredItemsRequest",
    "SetMonitoringModeRequest",
];

/// The secure channel's own messages: open (and renew) and close. `Hello`
/// is recorded as its own kind.
pub const CHANNEL_MESSAGES: &[&str] = &["OpenSecureChannelRequest", "CloseSecureChannelRequest"];

/// Services that change a server, never sent. Named so a failure says
/// which; the allowlist refuses them, and everything else, anyway.
pub const FORBIDDEN: &[&str] = &[
    "WriteRequest",
    "CallRequest",
    "HistoryUpdateRequest",
    "AddNodesRequest",
    "AddReferencesRequest",
    "DeleteNodesRequest",
    "DeleteReferencesRequest",
];

/// Whether `request` is on the allowlist. Unknown types and chunks that
/// could not be decoded are not.
pub fn allowed(request: &Request) -> bool {
    match request {
        Request::Hello => true,
        Request::Service(name) => {
            SERVICES.contains(&name.as_str()) || CHANNEL_MESSAGES.contains(&name.as_str())
        }
        Request::UnknownType(_) | Request::Undecodable(_) => false,
    }
}

/// The requests that are not on the allowlist.
pub fn refused(requests: &[Request]) -> Vec<&Request> {
    requests.iter().filter(|r| !allowed(r)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_forbidden_service_is_on_the_allowlist() {
        for name in FORBIDDEN {
            assert!(!allowed(&Request::Service((*name).to_owned())), "{name}");
        }
    }
}

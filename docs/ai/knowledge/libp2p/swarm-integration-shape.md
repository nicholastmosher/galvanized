# libp2p integration shape: Swarm, behaviours, request-response, gossipsub

**Learned:** 2026-12-13 · **Updated:** —
**Applies to:** rust-libp2p checkout `b8c3b282` (2022-09-05) — pre-0.5×-era;
re-verify against the version adopted for ticket 002/013 before relying on
type-level details
**Confidence:** relayed (read-only survey of the pinned checkout; not
re-read this session beyond the pin; no in-tree corroboration exists —
`crates/unused_libp2p-ui` is an abandoned experiment)
**Sources:** ticket `002-subduction-keyhive-exploration/013` and `/014`
(research briefs; 014 §"Design" caveat) · the survey's cited paths:
`swarm/src/lib.rs` (`Swarm`, `SwarmEvent`), `swarm/src/behaviour.rs`
(`NetworkBehaviour` + derive), `protocols/request-response/src/lib.rs`,
`protocols/gossipsub/src/behaviour.rs`,
`examples/{ping,chat-tokio,gossipsub-chat}.rs`

## The integration surface

- **`Swarm` is the single runtime object and it is poll-driven**: no
  callback API; the app drives `listen_on(Multiaddr)`/`dial(...)` and
  consumes `SwarmEvent` from the stream; the canonical structure is one
  event loop (`examples/ping.rs`; `examples/chat-tokio.rs` selects between
  swarm events and a command channel).
- **Behaviours compose** through the `#[derive(NetworkBehaviour)]`
  macro, which generates a delegating impl over sub-behaviours; the
  aggregate inbound events become a wrapper enum the app defines
  (`out_event` + per-sub-behaviour `From` impls).
- **request-response** is generic over a codec (the app owns the wire
  format): outbound `send_request(peer, req) -> RequestId`,
  `send_response(ResponseChannel, resp)`; inbound is an event carrying a
  `ResponseChannel` **the app must retain across event-loop turns**
  (dropping it = `InboundFailure::ResponseOmission`); the adapter must
  keep RequestId↔app correlation maps.
- **gossipsub**: constructed with `MessageAuthenticity` + `Config`;
  `subscribe(topic)`/`publish(topic, data)`; inbound messages carry the
  *forwarder* as `propagation_source` (not necessarily the author); the
  validation path uses `report_message_validation_result(...,
  MessageAcceptance)`; the app supplies the `MessageId` hash function.
- **Leak surface a port must wrap:** `PeerId`, `Multiaddr`, `Keypair`,
  `Swarm`/`SwarmBuilder`, `SwarmEvent`, the behaviour derive, and
  per-protocol event types (`GossipsubEvent`, `TopicHash`, `MessageId`,
  `RequestResponseEvent`, `RequestId`, `ResponseChannel`).

## Hexagonal consequence (conclusion of ticket 002/014)

Because the runtime is poll-driven and behaviour methods are synchronous
state mutations usable on loop turns, a libp2p *outbound* adapter wants a
**command-queue + event-drain split** (the app layer sends commands; the
adapter drains events into the domain), unlike iroh's accept-handler model
where one port's async method can mirror the transport. This structural
contrast — not the 2022 type names — is what ticket 002/013's experiment
would test.

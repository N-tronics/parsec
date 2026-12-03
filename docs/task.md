# Task: Concurrent Chunk Fetcher in Async Rust

## 1. Overview

A file has been split into **M chunks**, and each chunk has been hashed with SHA-256. Copies of the full file live on **N known peers** (IP addresses given, assumed always online). You are a **joining peer** holding only a small manifest. The job of the joining peer is to download chunks from those peers, verify each one, and reassemble the original file. Split the load of downloading the chunks between multiple peers. 

You will build **both sides**: the peer server that serves chunks and the joining client that fetches them. Protocol, transport, and architecture are your design decisions.

## 2. Learning Goals

- Rust fundamentals and internals: ownership and borrowing across tasks, `Send`/`Sync`, lifetimes, error handling, traits, and what an `async fn` actually compiles into.
- Async Rust: runtime concepts, tasks, futures, timeouts, cancellation, and bounded concurrency.
- Network programming: framing, protocol design, partial reads and writes, failure handling.
- Engineering practice: a test framework built alongside the code, so nothing runs untested.

## 3. Given

- A manifest containing the SHA-256 hash of each chunk, the chunk count M, and the SHA-256 hash of the whole file.
- A list of N peer addresses, all online, each holding a full copy of the file.
- Chunks are kilobyte-scale; the overall scale is small.

## 4. Requirements

**Functional**
- Peer server: given a chunk index, return that chunk. Able to handle multiple clients at once.
- Joining client: fetch all M chunks across the N peers, verify each against the manifest, and write the reassembled file in the correct order.
- Verify the final file against the whole-file hash.
- The joiner only downloads; it never serves chunks.

**Fetching behavior**
- Balance chunk requests across peers. How many peers and connections you use at once is your choice.
- On failure (timeout, connection error, hash mismatch): retry a small, bounded number of times, then try that chunk from a different peer.
- If a chunk cannot be fetched from any peer, fail clearly and report which chunk.

**Constraints**
- Use async Rust. The runtime and crates (including a SHA-256 crate) are your choice. Do not implement SHA-256 yourself.
- Never trust data from the network: validate everything before use.
- Testable via local Docker containers.

## 5. Implementation Plan

### Step 0: Project setup
Create a Cargo project with a library crate (core logic) and binaries or subcommands for the peer and the joiner. Choose your async runtime and dependencies. Establish a quality gate you run on every change: formatting, linting, and tests.
*Checkpoint:* explain why you split logic into a library rather than keeping it all in `main`.

### Step 1: Manifest and error types
Define the manifest data structure and a way to load and validate it (chunk count matches hash list, hashes are well-formed). Define your own error types for the project rather than using stringly-typed errors.
*Tests:* valid manifest, malformed manifest, wrong chunk count.

### Step 2: Hashing and verification
Wrap the crypto crate in a small verification module: hash a byte buffer, compare to an expected hash, and report mismatches as typed errors.
*Tests:* known SHA-256 test vectors, matching and mismatching chunks, empty input.

### Step 3: Protocol design
Write a short design note (in the repo) describing your protocol before coding it: transport, how requests and responses are framed, how errors are signalled (e.g. unknown chunk index), and size limits. Then implement encoding and decoding as pure functions separate from any socket code.
*Tests:* round-trip encode/decode, truncated messages, oversized lengths, garbage input.
*Checkpoint:* explain how your design handles a read that returns fewer bytes than expected.

### Step 4: Peer server
Implement the async server: load the file, split it into chunks by the agreed chunk size, listen for connections, and serve requested chunks. Each connection must be handled concurrently without blocking others. Return a proper error response for invalid requests.
*Tests:* unit tests for chunk slicing (including a short final chunk); integration test with a local client against the server on a loopback port.

### Step 5: Single-chunk client
Implement fetching one chunk from one peer: connect, send request, read the response, verify the hash. Apply timeouts to every network step.
*Tests:* success, hash mismatch, peer closes mid-transfer, peer never responds.
*Checkpoint:* explain what happens to a future when its timeout fires.

### Step 6: Retry and failover
Add the bounded retry for a chunk on one peer, then fall over to another peer, tracking which peers have already been tried for that chunk. Decide and document what counts as retryable.
*Tests:* use fake or misbehaving peers (corrupt data, slow, refusing connections) to exercise retry, failover, and total failure.

### Step 7: Concurrent scheduler
Build the component that spreads M chunk downloads across N peers. Decide how work is assigned (static split, shared work queue, etc.), how many fetches run at once, and how load stays balanced when a peer is slow. Make sure results are collected without data races and without holding locks across await points carelessly.
*Tests:* all chunks fetched exactly once, behavior when one peer is much slower, behavior when one peer fails every request.
*Checkpoint:* explain which shared state you used (shared memory vs message passing) and why it is safe.

### Step 8: Reassembly and final verification
Place chunks in index order regardless of arrival order, write the output file, and verify the whole-file hash. Choose whether to hold chunks in memory or write at offsets as they arrive, and justify it.
*Tests:* chunks arriving out of order, missing chunk, final-hash mismatch.

### Step 9: CLI and observability
Add a command-line interface (manifest path, peer list, output path, optional tuning knobs such as concurrency and retry count) and structured logging so a run can be diagnosed.

### Step 10: Docker-based integration testing
Create container images and a compose setup running N peer containers plus the joiner. Verify that the output file is byte-identical to the original. Add scenarios where some peers are slow, serve corrupt chunks, or are stopped mid-run (when testing failover).
*Deliverable:* a single command that builds, runs the unit tests, then runs the integration scenarios, failing early if tests fail.

### Step 11: Review and reflection
Run the full quality gate, remove unnecessary `clone`s and `unwrap`s, and write a short README covering design decisions and how to run everything. Answer in writing:
- How does the compiler turn an `async fn` into a state machine?
- Why must data moved into a spawned task satisfy `Send` and `'static`?
- What happens to in-flight work if the main task exits or is cancelled?

## 6. Definition of Done

- Unit tests and integration tests pass from a single entry point, and the unit tests run before any execution.
- The joiner produces a file whose whole-file hash matches the manifest, in the Docker setup.
- Corrupt chunks and failing peers are handled via retry and failover.
- The protocol design note and README exist.
- The code passes formatting and lint checks.

## 7. Optional Extensions

- Peer discovery instead of a fixed peer list.
- Resume an interrupted download.
- Prefer faster peers dynamically.
- Add a progress display.
- Add authentication or encryption on the connection.

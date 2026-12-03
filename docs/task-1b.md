# Task 2: Verified, Concurrent Chunk Fetcher in Async Rust

## 1. Overview

Extend your Task 1 project. The joining peer must now **verify every chunk with SHA-256** and fetch chunks **concurrently using async Rust**, balancing work across the N peers, with retry and failover on failure.

Same scenario: a file split into **M chunks**, full copies on **N always-online peers**, and a joining peer that only downloads (it never serves chunks). You still write both sides, and the protocol remains your design.

## 2. Learning Goals

- Async Rust: runtimes, tasks, futures, timeouts, cancellation, and bounded concurrency.
- Rust internals: what an `async fn` compiles to, `Send` and `'static` requirements, shared state versus message passing.
- Network programming under failure: slow, corrupt, and unresponsive peers.
- Treating tests as a gate: nothing runs until the unit and integration tests pass, including async and failure scenarios.

## 3. Given

- A manifest now containing the SHA-256 hash of each chunk, the chunk count M, the chunk size, and the SHA-256 hash of the whole file.
- A list of N peer addresses, all online, each with a full copy of the file.
- Kilobyte-scale chunks; small overall scale.

## 4. Requirements

**Verification**
- Check every received chunk against its manifest hash before accepting it.
- After reassembly, verify the whole file against the whole-file hash.
- Use a SHA-256 crate. Do not implement the hash yourself.

**Async and concurrency**
- Port both the peer server and the joiner to async Rust. Runtime and crates are your choice.
- The server handles multiple clients concurrently.
- The joiner fetches multiple chunks at once and balances them across peers. How many peers and connections you use at once is your decision, but it must be bounded and configurable.

**Failure handling**
- Apply timeouts to every network step.
- On a failure (timeout, connection error, or hash mismatch), retry a small, bounded number of times, then try that chunk from a different peer.
- If a chunk cannot be fetched from any peer, fail clearly and report which chunk.

## 5. Testing Approach (Required)

- **Quality gate carried over and extended:** formatting, linting, unit tests, and integration tests run in a single command. Running the program requires the gate to pass first.
- **Regression:** your Task 1 tests must still pass after the port, adapted as needed. This shows behavior was preserved.
- **Unit tests:** hash verification (known test vectors, mismatch, empty input), scheduler logic, and retry and failover decisions. Keep decision logic in plain functions so it can be tested without a network.
- **Async tests:** use your runtime's test support. Avoid real sleeps in tests where possible; prefer controllable time or short timeouts so the suite stays fast.
- **Fake peers:** write test peers that behave badly on purpose: corrupt data, slow responses, accept-then-hang, close mid-transfer, refuse connections. Use them to test retry, failover, and total failure.
- **Docker integration:** N peer containers plus the joiner, with failure scenarios injected (a corrupt peer, a slow peer, a stopped peer). The output must be byte-identical to the original in every scenario that should succeed.

## 6. Implementation Plan

### Step 0: Baseline and gate
Confirm Task 1 passes its gate. Add the async runtime and SHA-256 crate, and extend the gate to cover the new tests. Commit a clean baseline before changing anything.

### Step 1: Hashing and manifest upgrade
Extend the manifest to carry per-chunk and whole-file hashes and validate them. Add a verification module that compares a buffer's hash with an expected one and reports typed errors.
*Tests:* known SHA-256 vectors, matching and mismatching buffers, malformed hex in the manifest, hash count not equal to M.

### Step 2: Verify in the synchronous client first
Before touching async, add verification to the existing sequential client. Treat a mismatch as an error.
*Tests:* a fake peer that returns corrupted bytes must cause a clear failure.
*Why this order:* it isolates one change at a time.

### Step 3: Async single-chunk fetch
Port the single-chunk client to async, with timeouts on connect, read, and the whole fetch.
*Tests:* success, hash mismatch, hang, early close.
*Checkpoint:* explain what happens to a future when its timeout fires, and what is dropped.

### Step 4: Async peer server
Port the server so many connections are served at once without blocking each other. Handle bad requests and disconnects without crashing or leaking tasks.
*Tests:* several simultaneous clients against one server.
*Checkpoint:* explain why a spawned task's data must be `Send` and `'static`, and how you satisfied that.

### Step 5: Retry and failover
Add bounded retries per peer, then failover to a different peer, tracking which peers were already tried for each chunk. Decide and document which errors are retryable.
*Tests:* fake peers covering retry success, failover success, and every peer failing.

### Step 6: Concurrent scheduler
Build the component that spreads M chunk downloads across N peers with bounded concurrency. Decide how work is assigned (a shared work queue, static partition, etc.) and how load stays balanced when a peer is slow. Collect results safely without holding locks across await points.
*Tests:* every chunk fetched exactly once, behavior with one very slow peer, behavior with one always-failing peer.
*Checkpoint:* explain whether you used shared state or message passing, and why it is safe.

### Step 7: Reassembly and final verification
Place chunks in index order regardless of arrival order, write the output file, and verify the whole-file hash. Decide whether to buffer in memory or write at offsets as chunks arrive, and justify it.
*Tests:* out-of-order arrival, a missing chunk, a whole-file hash mismatch.

### Step 8: CLI and observability
Expose settings (peers, concurrency limit, retry count, timeouts, paths) and add logging that makes a run diagnosable, including which peer served each chunk and which retries or failovers happened.

### Step 9: Docker failure scenarios
Extend the Docker setup with injected failures: a peer serving corrupt chunks, a slow peer, and a peer stopped mid-run. Script each scenario and assert the output file is correct. Add a single command that runs the gate and then all scenarios.

### Step 10: Review and reflection
Run the full gate, remove unnecessary `clone`s and `unwrap`s, and update the README. Answer in writing:
- How does the compiler turn an `async fn` into a state machine?
- What happens to in-flight work if the main task is cancelled or exits?
- Where could your scheduler deadlock or starve, and how do your tests rule that out?

## 7. Definition of Done

- The gate passes and is a prerequisite of running the program.
- The joiner produces a file matching the whole-file hash in Docker, including the failure scenarios.
- Corrupt chunks and failing peers are handled via retry and failover.
- Task 1 regression tests still pass.
- Updated protocol note and README exist.

## 8. Optional Extensions

- Dynamic preference for faster peers.
- Resume an interrupted download.
- A progress display.
- Peer discovery instead of a fixed list.
- Encrypted or authenticated connections.

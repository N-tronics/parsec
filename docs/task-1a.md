# Task 1: Synchronous Chunk Fetcher in Rust

## 1. Overview

A file has been split into **M chunks**. Copies of the full file live on **N known peers** (IP addresses given, always online). You are a **joining peer**. Download every chunk from the peers, in order, one at a time, and reassemble the original file.

You build **both sides**: a peer server that serves chunks, and a joining client that fetches them. Protocol and design are yours to decide.

This task is deliberately simple: **blocking code only**. There is **no hash verification** and **no async Rust** yet. Both come in Task 2.

## 2. Learning Goals

- Core Rust: ownership, borrowing, structs, enums, `Result`, error handling, modules, and traits.
- Blocking network programming with the standard library: connect, read, write, partial reads.
- Designing a small protocol with explicit framing.
- Building a test suite alongside the code, so the program is never run untested.

## 3. Given

- A minimal manifest containing the chunk count M and the chunk size (hash fields are ignored in this task).
- A list of N peer addresses, each holding a full copy of the file.
- Chunks are kilobyte-scale.

## 4. Requirements

- **Peer server:** given a chunk index, return that chunk. A blocking, one-connection-at-a-time server is acceptable.
- **Joining client:** loop over chunk indices in order. For each chunk, fetch it from a peer, choosing peers in a simple scheme you define (for example, rotating through the N peers). Everything is sequential: one request at a time.
- **Reassembly:** write the chunks to an output file in the correct order.
- **Errors:** an unreachable peer, an invalid index, or a short read must produce a clear error, not a panic. No retry logic is required.
- Use only the standard library for networking and I/O.

## 5. Testing Approach (Required)

Testing is part of the deliverable, not an afterthought.

- **Quality gate:** one command (script, Makefile target, or Cargo alias) that runs formatting, linting, and all tests. The command that runs the program must run this gate first and stop if it fails.
- **Unit tests** for logic that needs no network: manifest parsing, protocol encode/decode, chunk slicing, and reassembly ordering.
- **Integration tests** over loopback: start a peer on a local port in the test, run the client against it, and compare the output file byte for byte with the original. Use OS-assigned ports so tests do not collide.
- **Error-path tests:** wrong index, closed connection, truncated response.
- Since there are no hashes yet, the byte-for-byte comparison with the original is your correctness check.

## 6. Implementation Plan

### Step 0: Project setup
Create a Cargo project with a library crate for core logic and a thin binary (or two binaries: peer and joiner). Set up the quality gate now, before writing features, and confirm it runs on an empty project.

### Step 1: Manifest
Define the manifest structure and parse it from a file. Validate it (nonzero chunk count and size, sensible values) and return typed errors.
*Tests:* valid manifest, missing field, malformed input, zero values.

### Step 2: Protocol design
Write a short design note in the repo: how a request names a chunk, how a response is framed (so the client knows where it ends), and how errors are signalled. Implement encoding and decoding as plain functions that work on byte buffers, separate from sockets.
*Tests:* round trip, truncated input, oversized lengths, invalid index.
*Checkpoint:* explain what happens when a single read returns fewer bytes than you asked for.

### Step 3: Chunk slicing (peer side)
Given the file and the chunk size, produce chunk `i`, including a shorter final chunk when the file size is not a multiple of the chunk size.
*Tests:* first, middle, last, and out-of-range chunks; file smaller than one chunk.

### Step 4: Peer server
Listen on a port, accept a connection, read a request, send the chunk or an error response, and continue. Never crash on bad input from a client.
*Tests:* loopback integration test using a raw client.

### Step 5: Single-chunk client
Connect to one peer, request one chunk, and read the full response. Return it or a typed error.
*Tests:* against a real loopback peer, plus a fake peer in the test that sends truncated data or closes early.
*Checkpoint:* explain who owns the buffer your function returns, and why.

### Step 6: Sequential fetch loop and reassembly
Loop over all M chunks, pick a peer for each using your scheme, fetch, and write to the output file in order.
*Tests:* full end-to-end on loopback with several peers and a multi-chunk file; the output must equal the original byte for byte, including the short-final-chunk case.

### Step 7: CLI and Docker run
Add a command-line interface (manifest path, peer list, output path). Provide a simple Docker setup that runs N peer containers and one joiner container, and confirm the output matches the original. The run command must pass the quality gate first.

## 7. Definition of Done

- Quality gate passes and is a prerequisite of running the program.
- The joiner reassembles the file correctly from multiple peers, sequentially, in Docker.
- Protocol design note and a short README exist.
- No `unwrap` on network or file results in non-test code.

## 8. Looking Ahead

Task 2 builds on this code. Keep your logic in testable functions and keep network code behind small interfaces, so it is easier to extend.

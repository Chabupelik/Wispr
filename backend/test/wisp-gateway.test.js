import test from "node:test";
import assert from "node:assert/strict";
import crypto from "node:crypto";
import { EventEmitter } from "node:events";
import { WebSocket } from "ws";
import {
	WispSession,
	encryptWispFrame,
	decryptWispFrame,
	isBlockedIp,
	WISP_TYPE_CONNECT,
	WISP_TYPE_DATA,
	WISP_TYPE_CONTINUE,
	WISP_TYPE_CLOSE,
	WISP_STREAM_TCP,
	CLOSE_REASON,
} from "../src/services/WispGateway.js";

function makeAesKey(salt = "test-wisp-salt") {
	return crypto.createHash("sha256").update(salt).digest();
}

function createMockWs() {
	const ws = new EventEmitter();
	ws.readyState = WebSocket.OPEN;
	ws.bufferedAmount = 0;
	ws.sentFrames = [];
	ws._socket = new EventEmitter();
	ws._socket.setNoDelay = () => {};
	ws._socket.setKeepAlive = () => {};
	ws.send = (buf, cb) => {
		ws.sentFrames.push(buf);
		if (typeof cb === "function") cb();
	};
	return ws;
}

function createMockNetSocket() {
	const sock = new EventEmitter();
	sock.destroyed = false;
	sock.paused = false;
	sock.written = [];
	sock.pause = () => {
		sock.paused = true;
	};
	sock.resume = () => {
		sock.paused = false;
	};
	sock.write = (chunk) => {
		sock.written.push(Buffer.from(chunk));
		return true;
	};
	sock.end = () => {
		sock.ended = true;
	};
	sock.destroy = () => {
		sock.destroyed = true;
	};
	return sock;
}

test("encryptWispFrame and decryptWispFrame roundtrip and tag verification", () => {
	const key = makeAesKey();
	const payload = Buffer.from("hello-wisp-tunnel-binary-\x00\xff");
	const encrypted = encryptWispFrame(key, WISP_TYPE_DATA, 42, payload);

	assert.equal(encrypted.length, 12 + 5 + payload.length + 16);

	const decrypted = decryptWispFrame(key, encrypted);
	assert.equal(decrypted[0], WISP_TYPE_DATA);
	assert.equal(decrypted.readUInt32LE(1), 42);
	assert.deepEqual(decrypted.subarray(5), payload);

	const tampered = Buffer.from(encrypted);
	tampered[tampered.length - 1] ^= 0x01;
	assert.throws(() => decryptWispFrame(key, tampered));
});

test("isBlockedIp rejects private/loopback/link-local and allows public IPs", () => {
	assert.equal(isBlockedIp("127.0.0.1"), true);
	assert.equal(isBlockedIp("10.0.0.5"), true);
	assert.equal(isBlockedIp("172.16.5.1"), true);
	assert.equal(isBlockedIp("192.168.1.1"), true);
	assert.equal(isBlockedIp("169.254.169.254"), true);
	assert.equal(isBlockedIp("100.64.0.1"), true);
	assert.equal(isBlockedIp("::1"), true);
	assert.equal(isBlockedIp("fe80::1"), true);
	assert.equal(isBlockedIp("fc00::1"), true);
	assert.equal(isBlockedIp("::ffff:127.0.0.1"), true);
	assert.equal(isBlockedIp("::ffff:192.168.0.10"), true);

	assert.equal(isBlockedIp("1.1.1.1"), false);
	assert.equal(isBlockedIp("8.8.8.8"), false);
	assert.equal(isBlockedIp("2606:4700:4700::1111"), false);
});

test("WispSession sends initial CONTINUE and blocks blacklisted hostnames", () => {
	const key = makeAesKey();
	const ws = createMockWs();
	const session = new WispSession(ws, key);

	session.start();
	assert.equal(ws.sentFrames.length, 1);

	const initPlain = decryptWispFrame(key, ws.sentFrames[0]);
	assert.equal(initPlain[0], WISP_TYPE_CONTINUE);
	assert.equal(initPlain.readUInt32LE(1), 0);
	assert.equal(initPlain.readUInt32LE(5), 128);

	// Connect to blacklisted hostname example.com
	const hostBytes = Buffer.from("example.com", "utf8");
	const connectPayload = Buffer.allocUnsafe(3 + hostBytes.length);
	connectPayload[0] = WISP_STREAM_TCP;
	connectPayload.writeUInt16LE(443, 1);
	hostBytes.copy(connectPayload, 3);

	const encConnect = encryptWispFrame(key, WISP_TYPE_CONNECT, 7, connectPayload);
	session.handleIncomingEncrypted(encConnect);

	assert.equal(ws.sentFrames.length, 2);
	const closePlain = decryptWispFrame(key, ws.sentFrames[1]);
	assert.equal(closePlain[0], WISP_TYPE_CLOSE);
	assert.equal(closePlain.readUInt32LE(1), 7);
	assert.equal(closePlain[5], CLOSE_REASON.HOST_BLOCKED);

	session.cleanup();
});

test("WispSession enforces ws bufferedAmount backpressure and fair scheduling", () => {
	const key = makeAesKey();
	const ws = createMockWs();
	const session = new WispSession(ws, key);
	session.start();
	ws.sentFrames.length = 0;

	// Enable per-stream RX flow control via stream 0 CONTINUE (window = 4)
	const winBuf = Buffer.allocUnsafe(4);
	winBuf.writeUInt32LE(16, 0);
	session.handleIncomingEncrypted(encryptWispFrame(key, WISP_TYPE_CONTINUE, 0, winBuf));

	const sock1 = createMockNetSocket();
	const sock2 = createMockNetSocket();
	const s1 = {
		id: 1,
		socket: sock1,
		connecting: false,
		closed: false,
		eofReceived: false,
		closeReason: CLOSE_REASON.VOLUNTARY,
		closeAfterWrite: false,
		writeQueue: [],
		writeDraining: false,
		consumedPackets: 0,
		readQueue: [Buffer.from("s1-p1"), Buffer.from("s1-p2")],
		inSendRing: false,
		clientCredits: 16,
		pausedByFlow: false,
	};
	const s2 = {
		id: 2,
		socket: sock2,
		connecting: false,
		closed: false,
		eofReceived: false,
		closeReason: CLOSE_REASON.VOLUNTARY,
		closeAfterWrite: false,
		writeQueue: [],
		writeDraining: false,
		consumedPackets: 0,
		readQueue: [Buffer.from("s2-p1")],
		inSendRing: false,
		clientCredits: 16,
		pausedByFlow: false,
	};

	session.streams.set(1, s1);
	session.streams.set(2, s2);
	session.enqueueStreamSend(s1);
	session.enqueueStreamSend(s2);
	session.flush();

	// Round-robin should interleave: s1-p1, s2-p1, s1-p2
	assert.equal(ws.sentFrames.length, 3);
	const order = ws.sentFrames.map((f) => {
		const dec = decryptWispFrame(key, f);
		return `${dec.readUInt32LE(1)}:${dec.subarray(5).toString()}`;
	});
	assert.deepEqual(order, ["1:s1-p1", "2:s2-p1", "1:s1-p2"]);

	// High bufferedAmount should pause all target sockets and stop flushing
	ws.sentFrames.length = 0;
	ws.bufferedAmount = 1024 * 1024;
	s1.readQueue.push(Buffer.from("blocked"));
	session.enqueueStreamSend(s1);
	session.flush();

	assert.equal(ws.sentFrames.length, 0);
	assert.equal(sock1.paused, true);
	assert.equal(sock2.paused, true);

	// Draining ws should resume sockets and flush buffered frame
	ws.bufferedAmount = 0;
	ws._socket.emit("drain");
	assert.equal(ws.sentFrames.length, 1);
	assert.equal(sock1.paused, false);
	assert.equal(sock2.paused, false);

	session.cleanup();
});

test("WispSession replenishes client TX credits via CONTINUE and pauses on zero RX credits", () => {
	const key = makeAesKey();
	const ws = createMockWs();
	const session = new WispSession(ws, key);
	session.start();
	ws.sentFrames.length = 0;

	// Opt into RX flow control with window = 2
	const winBuf = Buffer.allocUnsafe(4);
	winBuf.writeUInt32LE(16, 0);
	session.handleIncomingEncrypted(encryptWispFrame(key, WISP_TYPE_CONTINUE, 0, winBuf));

	const sock = createMockNetSocket();
	const stream = {
		id: 5,
		socket: sock,
		connecting: false,
		closed: false,
		eofReceived: false,
		closeReason: CLOSE_REASON.VOLUNTARY,
		closeAfterWrite: false,
		writeQueue: [],
		writeDraining: false,
		consumedPackets: 0,
		readQueue: [],
		inSendRing: false,
		clientCredits: 1,
		pausedByFlow: false,
	};
	session.streams.set(5, stream);

	// 2 incoming chunks from target: 1 should send immediately, 2nd should wait until CONTINUE
	stream.readQueue.push(Buffer.from("chunk-1"), Buffer.from("chunk-2"));
	session.enqueueStreamSend(stream);
	session.updateTargetSocketPause(stream);
	session.flush();

	assert.equal(ws.sentFrames.length, 1);
	assert.equal(decryptWispFrame(key, ws.sentFrames[0]).subarray(5).toString(), "chunk-1");
	assert.equal(stream.clientCredits, 0);
	assert.equal(sock.paused, true);

	// Client sends CONTINUE(+2) -> 2nd chunk sends and socket resumes
	const addBuf = Buffer.allocUnsafe(4);
	addBuf.writeUInt32LE(2, 0);
	session.handleIncomingEncrypted(encryptWispFrame(key, WISP_TYPE_CONTINUE, 5, addBuf));

	assert.equal(ws.sentFrames.length, 2);
	assert.equal(decryptWispFrame(key, ws.sentFrames[1]).subarray(5).toString(), "chunk-2");
	assert.equal(sock.paused, false);

	// Client sends 48 DATA packets -> server should send CONTINUE(128)
	ws.sentFrames.length = 0;
	for (let i = 0; i < 48; i++) {
		session.handleIncomingEncrypted(encryptWispFrame(key, WISP_TYPE_DATA, 5, Buffer.from("x")));
	}
	assert.equal(sock.written.length, 48);
	assert.equal(ws.sentFrames.length, 1);
	const contPlain = decryptWispFrame(key, ws.sentFrames[0]);
	assert.equal(contPlain[0], WISP_TYPE_CONTINUE);
	assert.equal(contPlain.readUInt32LE(1), 5);
	assert.equal(contPlain.readUInt32LE(5), 128);

	session.cleanup();
});

test("encryptWispFrame generates unique nonces across frames from pool", () => {
	const key = makeAesKey();
	const nonces = new Set();
	for (let i = 0; i < 400; i++) {
		const frame = encryptWispFrame(key, WISP_TYPE_DATA, 1, Buffer.from("nonce-check"));
		nonces.add(frame.subarray(0, 12).toString("hex"));
	}
	assert.equal(nonces.size, 400);
});

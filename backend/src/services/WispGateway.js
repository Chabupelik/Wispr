import net from "node:net";
import dns from "node:dns/promises";
import crypto from "node:crypto";
import { WebSocket } from "ws";

export const WISP_TYPE_CONNECT = 0x01;
export const WISP_TYPE_DATA = 0x02;
export const WISP_TYPE_CONTINUE = 0x03;
export const WISP_TYPE_CLOSE = 0x04;
export const WISP_STREAM_TCP = 0x01;

export const CLOSE_REASON = {
	UNKNOWN: 0x01,
	VOLUNTARY: 0x02,
	NETWORK_ERROR: 0x03,
	CONN_REFUSED: 0x44,
	TRANSFER_TIMEOUT: 0x47,
	HOST_BLOCKED: 0x48,
};

const STREAM_TX_BUFFER_SIZE = 128;
const STREAM_CONTINUE_THRESHOLD = 48;
const DEFAULT_CLIENT_RX_WINDOW = 256;
const MAX_STREAM_WRITE_QUEUE = 256;
const MAX_READ_QUEUE_CHUNKS = 96;
const MAX_READ_QUEUE_BYTES = 1024 * 1024;
const MAX_WISP_DATA_CHUNK = 16384;
const WS_HIGH_WATER_MARK = 512 * 1024;
const WS_LOW_WATER_MARK = 128 * 1024;
const MAX_PACKETS_PER_FLUSH_TURN = 48;
const BACKPRESSURE_RETRY_MS = 5;
const DNS_TTL_MS = 120_000;
const DNS_CACHE_MAX_SIZE = 4096;
const TCP_CONNECT_TIMEOUT_MS = 15_000;

const DEFAULT_HOSTNAME_BLACKLIST = [/example\.com/i];

const dnsCache = new Map();
const dnsInFlight = new Map();

function ipv4ToInt(ip) {
	const parts = ip.split(".");
	if (parts.length !== 4) return null;
	let out = 0;
	for (let i = 0; i < 4; i++) {
		const n = Number(parts[i]);
		if (!Number.isInteger(n) || n < 0 || n > 255) return null;
		out = (out << 8) | n;
	}
	return out >>> 0;
}

function isBlockedIpv4(ip) {
	const v = ipv4ToInt(ip);
	if (v === null) return false;
	const a = (v >>> 24) & 0xff;
	const b = (v >>> 16) & 0xff;
	const c = (v >>> 8) & 0xff;

	if (a === 0) return true; // 0.0.0.0/8
	if (a === 10) return true; // 10.0.0.0/8
	if (a === 100 && b >= 64 && b <= 127) return true; // 100.64.0.0/10 CGNAT
	if (a === 127) return true; // 127.0.0.0/8 loopback
	if (a === 169 && b === 254) return true; // 169.254.0.0/16 link-local / metadata
	if (a === 172 && b >= 16 && b <= 31) return true; // 172.16.0.0/12 private
	if (a === 192 && b === 0 && c === 0) return true; // 192.0.0.0/24
	if (a === 192 && b === 0 && c === 2) return true; // 192.0.2.0/24 TEST-NET-1
	if (a === 192 && b === 88 && c === 99) return true; // 192.88.99.0/24
	if (a === 192 && b === 168) return true; // 192.168.0.0/16 private
	if (a === 198 && (b === 18 || b === 19)) return true; // 198.18.0.0/15 benchmark
	if (a === 198 && b === 51 && c === 100) return true; // 198.51.100.0/24 TEST-NET-2
	if (a === 203 && b === 0 && c === 113) return true; // 203.0.113.0/24 TEST-NET-3
	if (a >= 224) return true; // multicast + reserved + broadcast
	return false;
}

export function isBlockedIp(ipStr) {
	if (!ipStr || typeof ipStr !== "string") return true;
	const ip = ipStr.trim().toLowerCase().split("%")[0];
	const version = net.isIP(ip);
	if (version === 4) {
		return isBlockedIpv4(ip);
	}
	if (version === 6) {
		if (ip === "::" || ip === "::1") return true;
		if (ip.startsWith("::ffff:")) {
			const embedded = ip.slice(7);
			if (net.isIP(embedded) === 4) {
				return isBlockedIpv4(embedded);
			}
			// Handle hex-encoded ::ffff:7f00:1
			const hexParts = embedded.split(":");
			if (hexParts.length === 2) {
				const hi = parseInt(hexParts[0], 16);
				const lo = parseInt(hexParts[1], 16);
				if (Number.isFinite(hi) && Number.isFinite(lo)) {
					const v4 = `${(hi >> 8) & 0xff}.${hi & 0xff}.${(lo >> 8) & 0xff}.${lo & 0xff}`;
					return isBlockedIpv4(v4);
				}
			}
			return true;
		}
		// fc00::/7 (ULA private), fe80::/10 (link-local), ff00::/8 (multicast)
		const firstHextet = parseInt(ip.split(":")[0] || "0", 16);
		if ((firstHextet & 0xfe00) === 0xfc00) return true;
		if ((firstHextet & 0xffc0) === 0xfe80) return true;
		if ((firstHextet & 0xff00) === 0xff00) return true;
		return false;
	}
	return false;
}

async function resolveHostname(hostname) {
	const ipType = net.isIP(hostname);
	if (ipType === 4 || ipType === 6) {
		return [{ address: hostname, family: ipType }];
	}

	const now = Date.now();
	const cached = dnsCache.get(hostname);
	if (cached && now - cached.time < DNS_TTL_MS) {
		return cached.records;
	}

	let pending = dnsInFlight.get(hostname);
	if (!pending) {
		pending = dns.lookup(hostname, { all: true, verbatim: false })
			.then((records) => {
				if (!records || records.length === 0) {
					throw new Error(`DNS returned empty records for ${hostname}`);
				}
				// Prefer IPv4 first to avoid broken IPv6 routes stalling TCP connect
				const sorted = [
					...records.filter((r) => r.family === 4),
					...records.filter((r) => r.family !== 4),
				];
				if (dnsCache.size >= DNS_CACHE_MAX_SIZE) {
					const oldestKey = dnsCache.keys().next().value;
					dnsCache.delete(oldestKey);
				}
				dnsCache.set(hostname, { time: Date.now(), records: sorted });
				return sorted;
			})
			.finally(() => {
				dnsInFlight.delete(hostname);
			});
		dnsInFlight.set(hostname, pending);
	}
	return await pending;
}

const NONCE_POOL_SIZE = 4092;
const noncePool = Buffer.allocUnsafe(NONCE_POOL_SIZE);
let noncePoolOffset = NONCE_POOL_SIZE;

function copyRandomNonce12(target, offset = 0) {
	if (noncePoolOffset + 12 > NONCE_POOL_SIZE) {
		crypto.randomFillSync(noncePool);
		noncePoolOffset = 0;
	}
	noncePool.copy(target, offset, noncePoolOffset, noncePoolOffset + 12);
	noncePoolOffset += 12;
}

/**
 * Encrypts a WISP frame [type (1B) | streamId (4B LE) | payload] into
 * [iv (12B) | ciphertext | authTag (16B)] using a single output allocation.
 */
export function encryptWispFrame(aesKey, type, streamId, payload = null) {
	const payloadLen = payload ? payload.length : 0;
	const out = Buffer.allocUnsafe(12 + 5 + payloadLen + 16);
	copyRandomNonce12(out, 0);

	const header = Buffer.allocUnsafe(5);
	header[0] = type;
	header.writeUInt32LE(streamId >>> 0, 1);

	const cipher = crypto.createCipheriv("aes-256-gcm", aesKey, out.subarray(0, 12));
	const c1 = cipher.update(header);
	c1.copy(out, 12);
	let offset = 12 + c1.length;

	if (payloadLen > 0) {
		const c2 = cipher.update(payload);
		c2.copy(out, offset);
		offset += c2.length;
	}

	cipher.final();
	cipher.getAuthTag().copy(out, offset);
	return out;
}

export function decryptWispFrame(aesKey, data) {
	const iv = data.subarray(0, 12);
	const authTag = data.subarray(data.length - 16);
	const ciphertext = data.subarray(12, data.length - 16);

	const decipher = crypto.createDecipheriv("aes-256-gcm", aesKey, iv);
	decipher.setAuthTag(authTag);
	const plaintext = decipher.update(ciphertext);
	decipher.final();
	return plaintext;
}

export class WispSession {
	constructor(clientWs, aesKey, { telegramId = null, logService = null, onTraffic = null, hostnameBlacklist = DEFAULT_HOSTNAME_BLACKLIST } = {}) {
		this.clientWs = clientWs;
		this.aesKey = aesKey;
		this.telegramId = telegramId;
		this.logService = logService;
		this.onTraffic = onTraffic;
		this.hostnameBlacklist = hostnameBlacklist;

		this.streams = new Map();
		this.ctrlQueue = [];
		this.activeSendRing = [];
		this.isFlushing = false;
		this.flushScheduled = false;
		this.backpressured = false;
		this.closed = false;

		this.rxFlowControlEnabled = false;
		this.rxWindow = DEFAULT_CLIENT_RX_WINDOW;

		this._boundOnWsDrain = () => this.onWsDrain();
		this._drainTimer = null;
	}

	start() {
		if (this.clientWs._socket) {
			if (typeof this.clientWs._socket.setNoDelay === "function") {
				this.clientWs._socket.setNoDelay(true);
			}
			if (typeof this.clientWs._socket.setKeepAlive === "function") {
				this.clientWs._socket.setKeepAlive(true, 15000);
			}
			this.clientWs._socket.on("drain", this._boundOnWsDrain);
		}

		// Initial WISP v1 server CONTINUE on stream 0 advertising client->server window
		this.enqueueContinue(0, STREAM_TX_BUFFER_SIZE);
		this.flush();
	}

	handleIncomingEncrypted(data) {
		if (this.closed) return;
		if (!Buffer.isBuffer(data) || data.length < 33) return; // 12 IV + 5 WISP + 16 Tag

		if (this.onTraffic) {
			this.onTraffic(data.length);
		}

		let plaintext;
		try {
			plaintext = decryptWispFrame(this.aesKey, data);
		} catch (err) {
			console.error("[WISP DECRYPT ERROR]", err.message);
			return;
		}

		if (plaintext.length < 5) return;

		const packetType = plaintext[0];
		const streamId = plaintext.readUInt32LE(1);
		const payload = plaintext.subarray(5);

		switch (packetType) {
			case WISP_TYPE_CONNECT:
				this.handleConnect(streamId, payload);
				break;
			case WISP_TYPE_DATA:
				this.handleData(streamId, payload);
				break;
			case WISP_TYPE_CONTINUE:
				this.handleContinue(streamId, payload);
				break;
			case WISP_TYPE_CLOSE:
				this.handleClientClose(streamId);
				break;
			default:
				break;
		}
	}

	handleConnect(streamId, payload) {
		if (streamId === 0 || payload.length < 3) return;
		if (this.streams.has(streamId)) return;

		const streamType = payload[0];
		const port = payload.readUInt16LE(1);
		const hostname = payload.subarray(3).toString("utf8").trim();

		if (streamType !== WISP_STREAM_TCP || !hostname || port <= 0 || port > 65535) {
			this.enqueueClose(streamId, CLOSE_REASON.HOST_BLOCKED);
			this.scheduleFlush();
			return;
		}

		for (const pattern of this.hostnameBlacklist) {
			if (pattern.test(hostname)) {
				this.enqueueClose(streamId, CLOSE_REASON.HOST_BLOCKED);
				this.scheduleFlush();
				return;
			}
		}

		if (this.telegramId && this.logService) {
			this.logService.log(this.telegramId, hostname, port);
		}

		const stream = {
			id: streamId,
			hostname,
			port,
			socket: null,
			connecting: true,
			closed: false,
			eofReceived: false,
			closeReason: CLOSE_REASON.VOLUNTARY,
			closeAfterWrite: false,
			writeQueue: [],
			writeDraining: false,
			consumedPackets: 0,
			readQueue: [],
			readQueueBytes: 0,
			inSendRing: false,
			clientCredits: this.rxWindow,
			pausedByFlow: false,
		};

		this.streams.set(streamId, stream);
		this.connectTargetSocket(stream);
	}

	async connectTargetSocket(stream) {
		let records;
		try {
			records = await resolveHostname(stream.hostname);
		} catch (_) {
			if (!stream.closed && !this.closed) {
				this.failStream(stream, CLOSE_REASON.NETWORK_ERROR);
			}
			return;
		}

		if (stream.closed || this.closed) return;

		for (const rec of records) {
			if (isBlockedIp(rec.address)) {
				this.failStream(stream, CLOSE_REASON.HOST_BLOCKED);
				return;
			}
		}

		const targetIp = records[0].address;
		const socket = net.createConnection({ host: targetIp, port: stream.port });
		stream.socket = socket;
		socket.setNoDelay(true);
		socket.setKeepAlive(true, 15000);

		const connectTimer = setTimeout(() => {
			if (stream.connecting && !stream.closed) {
				socket.destroy(new Error("TCP connect timeout"));
			}
		}, TCP_CONNECT_TIMEOUT_MS);
		if (connectTimer.unref) connectTimer.unref();

		socket.on("connect", () => {
			clearTimeout(connectTimer);
			if (stream.closed || this.closed) {
				socket.destroy();
				return;
			}
			stream.connecting = false;
			this.flushWriteQueue(stream);
		});

		socket.on("data", (chunk) => {
			if (stream.closed || this.closed) return;

			if (chunk.length <= MAX_WISP_DATA_CHUNK) {
				stream.readQueue.push(chunk);
			} else {
				for (let off = 0; off < chunk.length; off += MAX_WISP_DATA_CHUNK) {
					stream.readQueue.push(chunk.subarray(off, Math.min(off + MAX_WISP_DATA_CHUNK, chunk.length)));
				}
			}
			stream.readQueueBytes = (stream.readQueueBytes || 0) + chunk.length;

			this.enqueueStreamSend(stream);
			this.updateTargetSocketPause(stream);
			this.scheduleFlush();
		});

		socket.on("drain", () => {
			if (stream.closed || this.closed) return;
			stream.writeDraining = false;
			this.flushWriteQueue(stream);
		});

		socket.on("end", () => {
			if (stream.closed || this.closed) return;
			stream.eofReceived = true;
			stream.closeReason = CLOSE_REASON.VOLUNTARY;
			if (stream.readQueue.length === 0) {
				this.finishStreamFromTarget(stream, CLOSE_REASON.VOLUNTARY);
			} else {
				this.enqueueStreamSend(stream);
				this.scheduleFlush();
			}
		});

		socket.on("error", (err) => {
			clearTimeout(connectTimer);
			if (stream.closed || this.closed) return;
			const reason = err?.code === "ECONNREFUSED"
				? CLOSE_REASON.CONN_REFUSED
				: (err?.message?.includes("timeout") ? CLOSE_REASON.TRANSFER_TIMEOUT : CLOSE_REASON.NETWORK_ERROR);
			stream.eofReceived = true;
			stream.closeReason = reason;
			if (stream.readQueue.length === 0) {
				this.finishStreamFromTarget(stream, reason);
			} else {
				this.enqueueStreamSend(stream);
				this.scheduleFlush();
			}
		});

		socket.on("close", (hadError) => {
			clearTimeout(connectTimer);
			if (stream.closed || this.closed) return;
			stream.eofReceived = true;
			if (!hadError && !stream.closeReason) {
				stream.closeReason = CLOSE_REASON.VOLUNTARY;
			}
			if (stream.readQueue.length === 0) {
				this.finishStreamFromTarget(stream, stream.closeReason || CLOSE_REASON.VOLUNTARY);
			} else {
				this.enqueueStreamSend(stream);
				this.scheduleFlush();
			}
		});
	}

	handleData(streamId, payload) {
		const stream = this.streams.get(streamId);
		if (!stream || stream.closed || stream.closeAfterWrite || payload.length === 0) return;

		if (stream.writeQueue.length >= MAX_STREAM_WRITE_QUEUE) {
			this.failStream(stream, CLOSE_REASON.NETWORK_ERROR);
			return;
		}

		// Copy slice out of decrypted buffer only if we need to queue; socket.write copies synchronously.
		if (stream.connecting || stream.writeDraining || stream.writeQueue.length > 0 || !stream.socket) {
			stream.writeQueue.push(Buffer.from(payload));
			return;
		}

		const ok = stream.socket.write(payload);
		stream.consumedPackets++;
		if (stream.consumedPackets >= STREAM_CONTINUE_THRESHOLD) {
			stream.consumedPackets = 0;
			this.enqueueContinue(stream.id, STREAM_TX_BUFFER_SIZE);
			this.scheduleFlush();
		}
		if (!ok) {
			stream.writeDraining = true;
		}
	}

	flushWriteQueue(stream) {
		if (!stream.socket || stream.closed || stream.connecting) return;

		while (stream.writeQueue.length > 0 && !stream.writeDraining) {
			const chunk = stream.writeQueue.shift();
			const ok = stream.socket.write(chunk);
			stream.consumedPackets++;
			if (!ok) {
				stream.writeDraining = true;
				break;
			}
		}

		if (stream.consumedPackets >= STREAM_CONTINUE_THRESHOLD && stream.writeQueue.length <= STREAM_CONTINUE_THRESHOLD) {
			stream.consumedPackets = 0;
			this.enqueueContinue(stream.id, Math.max(1, STREAM_TX_BUFFER_SIZE - stream.writeQueue.length));
			this.scheduleFlush();
		}

		if (stream.closeAfterWrite && stream.writeQueue.length === 0 && !stream.writeDraining) {
			this.destroyStream(stream);
		}
	}

	handleContinue(streamId, payload) {
		if (payload.length < 4) return;
		const val = payload.readUInt32LE(0);

		if (streamId === 0) {
			this.rxFlowControlEnabled = true;
			this.rxWindow = Math.max(16, Math.min(512, val));
			for (const stream of this.streams.values()) {
				stream.clientCredits = Math.min(this.rxWindow, stream.clientCredits);
			}
			return;
		}

		const stream = this.streams.get(streamId);
		if (!stream || stream.closed) return;

		if (!this.rxFlowControlEnabled) {
			this.rxFlowControlEnabled = true;
		}

		stream.clientCredits = Math.min(this.rxWindow, stream.clientCredits + val);
		if (stream.readQueue.length > 0 && stream.clientCredits > 0) {
			this.enqueueStreamSend(stream);
			this.scheduleFlush();
		}
		this.updateTargetSocketPause(stream);
	}

	handleClientClose(streamId) {
		const stream = this.streams.get(streamId);
		if (!stream) return;

		if (stream.writeQueue.length > 0 || stream.writeDraining) {
			stream.closeAfterWrite = true;
			stream.readQueue.length = 0;
			stream.readQueueBytes = 0;
			return;
		}
		this.destroyStream(stream);
	}

	failStream(stream, reason) {
		if (stream.closed) return;
		stream.closed = true;
		this.streams.delete(stream.id);
		if (stream.socket && !stream.socket.destroyed) {
			stream.socket.destroy();
		}
		this.enqueueClose(stream.id, reason);
		this.scheduleFlush();
	}

	finishStreamFromTarget(stream, reason) {
		if (stream.closed) return;
		stream.closed = true;
		this.streams.delete(stream.id);
		if (stream.socket && !stream.socket.destroyed) {
			stream.socket.destroy();
		}
		this.enqueueClose(stream.id, reason);
		this.scheduleFlush();
	}

	destroyStream(stream) {
		if (stream.closed) return;
		stream.closed = true;
		this.streams.delete(stream.id);
		stream.writeQueue.length = 0;
		stream.readQueue.length = 0;
		stream.readQueueBytes = 0;
		if (stream.socket && !stream.socket.destroyed) {
			stream.socket.end();
			const sock = stream.socket;
			const t = setTimeout(() => {
				if (!sock.destroyed) sock.destroy();
			}, 1000);
			if (t.unref) t.unref();
		}
	}

	enqueueContinue(streamId, bufferRemaining) {
		const payload = Buffer.allocUnsafe(4);
		payload.writeUInt32LE(bufferRemaining >>> 0, 0);
		this.ctrlQueue.push({ type: WISP_TYPE_CONTINUE, streamId, payload });
	}

	enqueueClose(streamId, reason) {
		const payload = Buffer.from([reason & 0xff]);
		this.ctrlQueue.push({ type: WISP_TYPE_CLOSE, streamId, payload });
	}

	enqueueStreamSend(stream) {
		if (!stream.inSendRing && !stream.closed && stream.readQueue.length > 0) {
			stream.inSendRing = true;
			this.activeSendRing.push(stream);
		}
	}

	updateTargetSocketPause(stream) {
		if (!stream.socket || stream.socket.destroyed || stream.connecting || stream.closed) return;

		const qBytes = stream.readQueueBytes || 0;
		const queueFull = stream.readQueue.length >= MAX_READ_QUEUE_CHUNKS || qBytes >= MAX_READ_QUEUE_BYTES;
		const noClientCredits = this.rxFlowControlEnabled && stream.clientCredits <= stream.readQueue.length;
		const wsBackpressured = this.backpressured || this.clientWs.bufferedAmount >= WS_HIGH_WATER_MARK;
		const shouldPause = queueFull || noClientCredits || wsBackpressured;

		if (shouldPause && !stream.pausedByFlow) {
			stream.pausedByFlow = true;
			stream.socket.pause();
		} else if (!shouldPause && stream.pausedByFlow) {
			// Hysteresis: resume when readQueue drops below half
			if (stream.readQueue.length <= MAX_READ_QUEUE_CHUNKS / 2 && qBytes <= MAX_READ_QUEUE_BYTES / 2) {
				stream.pausedByFlow = false;
				stream.socket.resume();
			}
		}
	}

	pauseAllTargetSockets() {
		for (const stream of this.streams.values()) {
			if (stream.socket && !stream.socket.destroyed && !stream.pausedByFlow) {
				stream.pausedByFlow = true;
				stream.socket.pause();
			}
		}
	}

	resumeEligibleTargetSockets() {
		for (const stream of this.streams.values()) {
			this.updateTargetSocketPause(stream);
		}
	}

	scheduleFlush() {
		if (this.closed || this.isFlushing || this.flushScheduled) return;
		this.flush();
	}

	onWsDrain() {
		if (this.closed) return;
		if (this._drainTimer) {
			clearTimeout(this._drainTimer);
			this._drainTimer = null;
		}
		if (this.clientWs.bufferedAmount <= WS_LOW_WATER_MARK) {
			this.backpressured = false;
			this.resumeEligibleTargetSockets();
			this.flush();
		} else {
			this.armBackpressureCheck();
		}
	}

	armBackpressureCheck() {
		if (this._drainTimer || this.closed) return;
		this._drainTimer = setTimeout(() => {
			this._drainTimer = null;
			this.onWsDrain();
		}, BACKPRESSURE_RETRY_MS);
		if (this._drainTimer.unref) this._drainTimer.unref();
	}

	sendEncrypted(type, streamId, payload, trackDrain = false) {
		if (this.closed || this.clientWs.readyState !== WebSocket.OPEN) return false;
		const encrypted = encryptWispFrame(this.aesKey, type, streamId, payload);
		if (this.onTraffic) {
			this.onTraffic(encrypted.length);
		}
		if (trackDrain) {
			this.clientWs.send(encrypted, () => this.onWsDrain());
		} else {
			this.clientWs.send(encrypted);
		}
		return true;
	}

	flush() {
		if (this.closed || this.isFlushing) return;
		if (this.clientWs.readyState !== WebSocket.OPEN) return;

		this.isFlushing = true;
		this.flushScheduled = false;
		let sentInTurn = 0;

		try {
			while (this.ctrlQueue.length > 0) {
				if (this.clientWs.readyState !== WebSocket.OPEN) return;
				const ctrl = this.ctrlQueue.shift();
				this.sendEncrypted(ctrl.type, ctrl.streamId, ctrl.payload);
				sentInTurn++;
				if (this.clientWs.bufferedAmount >= WS_HIGH_WATER_MARK) {
					this.backpressured = true;
					this.pauseAllTargetSockets();
					this.armBackpressureCheck();
					return;
				}
			}

			let emptyPasses = 0;
			while (this.activeSendRing.length > 0 && sentInTurn < MAX_PACKETS_PER_FLUSH_TURN) {
				if (this.clientWs.readyState !== WebSocket.OPEN) return;
				if (this.clientWs.bufferedAmount >= WS_HIGH_WATER_MARK) {
					this.backpressured = true;
					this.pauseAllTargetSockets();
					this.armBackpressureCheck();
					return;
				}

				const ringLen = this.activeSendRing.length;
				const stream = this.activeSendRing.shift();
				stream.inSendRing = false;

				if (stream.closed) {
					emptyPasses = 0;
					continue;
				}

				if (stream.readQueue.length === 0) {
					if (stream.eofReceived) {
						this.finishStreamFromTarget(stream, stream.closeReason || CLOSE_REASON.VOLUNTARY);
					}
					emptyPasses = 0;
					continue;
				}

				if (this.rxFlowControlEnabled && stream.clientCredits <= 0) {
					// Re-park in ring until client CONTINUE arrives, track consecutive skips to exit loop
					stream.inSendRing = true;
					this.activeSendRing.push(stream);
					emptyPasses++;
					if (emptyPasses >= ringLen) {
						break;
					}
					continue;
				}

				emptyPasses = 0;
				const chunk = stream.readQueue.shift();
				stream.readQueueBytes = Math.max(0, (stream.readQueueBytes || chunk.length) - chunk.length);
				const hitHighWater = this.clientWs.bufferedAmount + chunk.length + 33 >= WS_HIGH_WATER_MARK;
				this.sendEncrypted(WISP_TYPE_DATA, stream.id, chunk, hitHighWater);
				if (this.rxFlowControlEnabled) {
					stream.clientCredits = Math.max(0, stream.clientCredits - 1);
				}
				sentInTurn++;

				if (stream.readQueue.length > 0) {
					this.enqueueStreamSend(stream);
				} else if (stream.eofReceived) {
					this.finishStreamFromTarget(stream, stream.closeReason || CLOSE_REASON.VOLUNTARY);
				}

				this.updateTargetSocketPause(stream);

				if (hitHighWater && this.clientWs.bufferedAmount >= WS_HIGH_WATER_MARK) {
					this.backpressured = true;
					this.pauseAllTargetSockets();
					this.armBackpressureCheck();
					return;
				}
			}

			// Drain any control packets (e.g., CLOSE/CONTINUE) generated during this turn immediately
			while (this.ctrlQueue.length > 0) {
				if (this.clientWs.readyState !== WebSocket.OPEN) return;
				if (this.clientWs.bufferedAmount >= WS_HIGH_WATER_MARK) {
					this.backpressured = true;
					this.pauseAllTargetSockets();
					this.armBackpressureCheck();
					return;
				}
				const ctrl = this.ctrlQueue.shift();
				this.sendEncrypted(ctrl.type, ctrl.streamId, ctrl.payload);
			}

			// If more work remains after yielding turn, continue immediately on next tick
			const hasReadyStream = this.activeSendRing.some(
				(s) => !s.closed && s.readQueue.length > 0 && (!this.rxFlowControlEnabled || s.clientCredits > 0)
			);
			if ((this.ctrlQueue.length > 0 || hasReadyStream) && !this.backpressured) {
				this.flushScheduled = true;
				setImmediate(() => {
					this.flushScheduled = false;
					this.flush();
				});
			}
		} finally {
			this.isFlushing = false;
		}
	}

	cleanup() {
		if (this.closed) return;
		this.closed = true;
		if (this._drainTimer) {
			clearTimeout(this._drainTimer);
			this._drainTimer = null;
		}
		if (this.clientWs._socket) {
			this.clientWs._socket.removeListener("drain", this._boundOnWsDrain);
		}
		this.ctrlQueue.length = 0;
		this.activeSendRing.length = 0;
		for (const stream of this.streams.values()) {
			stream.closed = true;
			stream.writeQueue.length = 0;
			stream.readQueue.length = 0;
			stream.readQueueBytes = 0;
			if (stream.socket && !stream.socket.destroyed) {
				stream.socket.destroy();
			}
		}
		this.streams.clear();
	}
}

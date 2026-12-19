import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import {
	isLocalNetworkAddress,
	isProbeAuthorized,
} from "../src/api/health.routes.js";
import { ed25519 } from "@noble/curves/ed25519.js";
import { loadSettings } from "../src/core/config.js";
import { createContainer } from "../src/core/container.js";
import {
	computeProofHmac,
	deriveSpake2SessionKeys,
	hashTranscriptAB,
	passwordToScalar,
	randomScalar,
	verifyProofHmac,
} from "../src/core/spake2.js";
import { createApp } from "../src/main.js";

const CLIENT_M_POINT = ed25519.Point.fromHex("15cfd18e385952982b6a8f8c7854963b58e34388c8e6dae891db756481a02312");
const CLIENT_N_POINT = ed25519.Point.fromHex("f04f2e7eb734b2a8f8b472eaf9c3c632576ac64aea650b496a8a20ff00e583c3");
const CURVE_ORDER = ed25519.Point.Fn.ORDER;

function startClientSpake2A({ password, idA, idB = "wispr-server" }) {
	const pwBuf = Buffer.from(password, "utf-8");
	const pwScalar = passwordToScalar(pwBuf);
	const x = randomScalar();
	const xPointBytes = Buffer.from(
		ed25519.Point.BASE.multiply(x).add(CLIENT_M_POINT.multiply(pwScalar)).toBytes(),
	);
	const msgA = Buffer.concat([Buffer.from([0x41]), xPointBytes]);

	return {
		msgA,
		finish(msgB) {
			assert.equal(msgB.length, 33);
			assert.equal(msgB[0], 0x42);
			const yPointBytes = msgB.subarray(1, 33);
			const yPoint = ed25519.Point.fromBytes(yPointBytes);
			const negPw = (CURVE_ORDER - pwScalar) % CURVE_ORDER;
			const zPoint = yPoint.add(CLIENT_N_POINT.multiply(negPw)).multiply(x);
			const masterKey = hashTranscriptAB(
				pwBuf,
				Buffer.from(idA, "utf-8"),
				Buffer.from(idB, "utf-8"),
				xPointBytes,
				yPointBytes,
				Buffer.from(zPoint.toBytes()),
			);
			return deriveSpake2SessionKeys(masterKey);
		},
	};
}

function createTestSettings() {
	return loadSettings({
		ROOT_DOMAIN: "example.test",
		JWT_SECRET: "super-secret-jwt-test-key",
		API_SECRET: "bot-secret-token",
	});
}

function createFakeRedis() {
	const store = new Map();
	return {
		store,
		async get(key) {
			return store.has(key) ? store.get(key) : null;
		},
		async set(key, value) {
			store.set(key, String(value));
		},
		async del(key) {
			store.delete(key);
		},
		async incrBy(key, delta) {
			const cur = Number.parseInt(store.get(key) || "0", 10);
			const next = cur + delta;
			store.set(key, String(next));
			return next;
		},
		async ping() {
			return "PONG";
		},
	};
}

function createFakeDb() {
	const users = [];
	const whitelists = [];
	const deviceEvents = [];
	const hwidNames = new Map();
	let nextUserId = 1;

	return {
		users,
		whitelists,
		deviceEvents,
		hwidNames,
		async query(sql, params = []) {
			const q = sql.trim();

			if (q.startsWith("SELECT id, type, value, name, created_at FROM whitelists")) {
				return { rows: [...whitelists] };
			}
			if (q.includes("INSERT INTO whitelists")) {
				const [type, value, name] = params;
				const idx = whitelists.findIndex((w) => w.type === type && w.value === value);
				if (idx >= 0) {
					whitelists[idx].name = name;
				} else {
					whitelists.push({ id: whitelists.length + 1, type, value, name, created_at: new Date().toISOString() });
				}
				return { rows: [] };
			}
			if (q.startsWith("DELETE FROM whitelists")) {
				const [type, value] = params;
				for (let i = whitelists.length - 1; i >= 0; i--) {
					if (whitelists[i].type === type && whitelists[i].value === value) {
						whitelists.splice(i, 1);
					}
				}
				return { rows: [] };
			}
			if (q.includes("FROM users WHERE telegram_id = $1")) {
				return { rows: users.filter((u) => u.telegram_id === String(params[0])) };
			}
			if (q.includes("FROM users WHERE id = $1")) {
				return { rows: users.filter((u) => u.id === params[0]) };
			}
			if (q.includes("INSERT INTO users (username, telegram_id)")) {
				const row = {
					id: `00000000-0000-0000-0000-${String(nextUserId++).padStart(12, "0")}`,
					username: params[0],
					telegram_id: params[1],
					is_active: true,
					created_at: new Date().toISOString(),
				};
				users.push(row);
				return { rows: [row] };
			}
			if (q.includes("SELECT id, username, is_active, created_at, telegram_id FROM users")) {
				return { rows: [...users] };
			}
			if (q.startsWith("INSERT INTO device_events")) {
				deviceEvents.push({
					id: deviceEvents.length + 1,
					device_id: params[0],
					user_id: params[1],
					event_type: params[2],
					browser_type: params[3],
					created_at: new Date().toISOString(),
				});
				return { rows: [] };
			}
			if (q.includes("INSERT INTO hwid_names")) {
				hwidNames.set(params[0], params[1]);
				return { rows: [] };
			}
			return { rows: [] };
		},
	};
}

async function buildTestServer() {
	const settings = createTestSettings();
	const db = createFakeDb();
	const redis = createFakeRedis();
	const container = createContainer({ db, redis, settings });
	const app = createApp({ container, logger: false, useCustomServerFactory: false });
	return { app, container, db, redis, settings };
}

test("bot auth blocks unauthenticated callers and registers users cleanly", async () => {
	const { app, container } = await buildTestServer();
	try {
		const unauthRes = await app.inject({
			method: "POST",
			url: "/api/auth/register",
			payload: { username: "alice", user_id: "12345" },
		});
		assert.equal(unauthRes.statusCode, 403);

		// Whitelist tg_id overrides provided username just like legacy behavior
		await container.firewallService.addWhitelist({
			type: "tg_id",
			value: "12345",
			name: "AssignedAlice",
		});

		const regRes = await app.inject({
			method: "POST",
			url: "/api/auth/register",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { username: "alice", user_id: "12345" },
		});
		assert.equal(regRes.statusCode, 200);
		const body = regRes.json();
		assert.equal(body.status, "ok");
		assert.equal(body.user.username, "AssignedAlice");

		const dupRes = await app.inject({
			method: "POST",
			url: "/api/auth/register",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { username: "alice", user_id: "12345" },
		});
		assert.equal(dupRes.statusCode, 409);
	} finally {
		await app.close();
	}
});

test("OTP generation, SPAKE2 zero-knowledge exchange, encrypted refresh, and per-session WISP HMAC work end-to-end", async () => {
	const { app, container, db } = await buildTestServer();
	try {
		await app.inject({
			method: "POST",
			url: "/api/auth/register",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { username: "bob", user_id: "777" },
		});

		const otpRes = await app.inject({
			method: "POST",
			url: "/api/auth/otp/generate",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { user_id: "777" },
		});
		assert.equal(otpRes.statusCode, 200);
		const { code } = otpRes.json();
		assert.match(code, /^\d{4}-\d{8}$/);
		const [identity, secret] = code.split("-");

		// Wrong OTP attempt still completes round 1 (no offline oracle) and fails confirmation
		const badClient = startClientSpake2A({ password: "00000000", idA: identity });
		const badExRes = await app.inject({
			method: "POST",
			url: "/api/auth/exchange",
			payload: { identity, point: badClient.msgA.toString("base64"), device_id: "hwid-1" },
		});
		assert.equal(badExRes.statusCode, 200);
		const badKeys = badClient.finish(Buffer.from(badExRes.json().point, "base64"));
		const badProof = computeProofHmac(badKeys.confirmClientKey, [
			badExRes.json().exchange_id,
			":",
			"hwid-1",
		]).toString("base64");
		const badConfirmRes = await app.inject({
			method: "POST",
			url: "/api/auth/exchange/confirm",
			payload: { exchange_id: badExRes.json().exchange_id, proof: badProof, device_id: "hwid-1" },
		});
		assert.equal(badConfirmRes.statusCode, 403);

		// Valid SPAKE2 exchange
		const client = startClientSpake2A({ password: secret, idA: identity });
		const exRes = await app.inject({
			method: "POST",
			url: "/api/auth/exchange",
			payload: { identity, point: client.msgA.toString("base64"), device_id: "hwid-1" },
		});
		assert.equal(exRes.statusCode, 200);
		const { exchange_id: exchangeId, point: pointB } = exRes.json();
		const sessionKeys = client.finish(Buffer.from(pointB, "base64"));
		const clientProof = computeProofHmac(sessionKeys.confirmClientKey, [
			exchangeId,
			":",
			"hwid-1",
		]).toString("base64");

		const confirmRes = await app.inject({
			method: "POST",
			url: "/api/auth/exchange/confirm",
			payload: { exchange_id: exchangeId, proof: clientProof, device_id: "hwid-1" },
		});
		assert.equal(confirmRes.statusCode, 200);
		const authData = container.security.decryptPayloadBufferWithKey(
			sessionKeys.apiEncKey,
			Buffer.from(confirmRes.json().encrypted_session, "base64"),
		);
		assert.ok(authData.accessToken);
		assert.ok(authData.refreshToken);
		assert.equal(
			verifyProofHmac(
				sessionKeys.confirmServerKey,
				[exchangeId, ":", authData.accessToken],
				authData.server_proof,
			),
			true,
		);
		assert.equal(db.deviceEvents.length, 1);
		assert.equal(db.deviceEvents[0].event_type, "login");

		// OTP cannot be replayed once confirmed
		const replayRes = await app.inject({
			method: "POST",
			url: "/api/auth/exchange",
			payload: { identity, point: client.msgA.toString("base64"), device_id: "hwid-1" },
		});
		assert.equal(replayRes.statusCode, 400);

		// Encrypted payload via X-Encrypted-Payload: 1 + per-session apiKey
		const encryptedReqBuf = container.security.encryptPayloadWithKey(sessionKeys.apiEncKey, {
			refresh_token: authData.refreshToken,
			device_id: "hwid-1",
		});
		const refreshRes = await app.inject({
			method: "POST",
			url: "/api/auth/refresh",
			headers: {
				"content-type": "application/octet-stream",
				"x-encrypted-payload": "1",
				"x-session-uid": authData.user.id,
			},
			payload: encryptedReqBuf,
		});
		assert.equal(refreshRes.statusCode, 200);
		assert.equal(refreshRes.headers["x-encrypted-payload"], "1");
		const decryptedBody = container.security.decryptPayloadBufferWithKey(
			sessionKeys.apiEncKey,
			refreshRes.rawPayload,
		);
		assert.equal(decryptedBody.status, "ok");
		assert.ok(decryptedBody.accessToken);

		// WISP HMAC check using session-derived wispMacKey still works after refresh
		const sessionStored = JSON.parse(await container.redis.get(`session:${authData.user.id}`));
		assert.ok(sessionStored.wispKey);
		assert.ok(sessionStored.wispMacKey);
		const ts = Math.floor(Date.now() / 1000).toString();
		const wispSig = computeProofHmac(sessionKeys.wispMacKey, [decryptedBody.accessToken, ":", ts]).toString("hex");
		assert.equal(
			container.security.verifyWispSignatureWithKey(
				Buffer.from(sessionStored.wispMacKey, "base64"),
				decryptedBody.accessToken,
				ts,
				wispSig,
			).ok,
			true,
		);

		// Mismatched device_id rejected
		const wrongDeviceRes = await app.inject({
			method: "POST",
			url: "/api/auth/refresh",
			payload: { refresh_token: authData.refreshToken, device_id: "hwid-other" },
		});
		assert.equal(wrongDeviceRes.statusCode, 403);

		// Protected tunnel assignment with Bearer token
		const assignRes = await app.inject({
			method: "POST",
			url: "/api/tunnel/assign",
			headers: { authorization: `Bearer ${decryptedBody.accessToken}` },
		});
		assert.equal(assignRes.statusCode, 200);
		assert.match(assignRes.json().domain, /\.example\.test$/);
	} finally {
		await app.close();
	}
});

test("whitelist management updates in-memory CIDR firewall rules and DELETE body works", async () => {
	const { app, container } = await buildTestServer();
	try {
		assert.equal(container.firewallService.isIpAllowed("10.20.30.40"), false);

		const addRes = await app.inject({
			method: "POST",
			url: "/api/admin/whitelists",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { type: "ip", value: "10.20.30.0/24", name: "Office" },
		});
		assert.equal(addRes.statusCode, 200);
		assert.equal(container.firewallService.isIpAllowed("10.20.30.40"), true);

		const delRes = await app.inject({
			method: "DELETE",
			url: "/api/admin/whitelists",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { type: "ip", value: "10.20.30.0/24" },
		});
		assert.equal(delRes.statusCode, 200);
		assert.equal(container.firewallService.isIpAllowed("10.20.30.40"), false);
	} finally {
		await app.close();
	}
});

test("browser download route rejects invalid filenames and missing files cleanly", async () => {
	const { app } = await buildTestServer();
	try {
		const badNameRes = await app.inject({
			method: "GET",
			url: "/api/browser/download/..%2Fpackage.json",
		});
		assert.equal(badNameRes.statusCode, 400);

		const missingRes = await app.inject({
			method: "GET",
			url: "/api/browser/download/nonexistent-build.exe",
		});
		assert.equal(missingRes.statusCode, 404);
	} finally {
		await app.close();
	}
});

test("device events, admin traffic, hwid_name, and user CRUD endpoints enforce auth and return expected contracts", async () => {
	const { app, db, container } = await buildTestServer();
	try {
		const anonEv = await app.inject({
			method: "POST",
			url: "/api/device/event",
			payload: { device_id: "hw-1", event_type: "open", browser_type: "normal" },
		});
		assert.equal(anonEv.statusCode, 200);
		assert.equal(db.deviceEvents[0].user_id, null);

		await app.inject({
			method: "POST",
			url: "/api/auth/register",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { username: "charlie", user_id: "999" },
		});
		const otpRes = await app.inject({
			method: "POST",
			url: "/api/auth/otp/generate",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { user_id: "999" },
		});
		const [identity, secret] = otpRes.json().code.split("-");
		const client = startClientSpake2A({ password: secret, idA: identity });
		const exRes = await app.inject({
			method: "POST",
			url: "/api/auth/exchange",
			payload: { identity, point: client.msgA.toString("base64"), device_id: "hw-1" },
		});
		const sessionKeys = client.finish(Buffer.from(exRes.json().point, "base64"));
		const proof = computeProofHmac(sessionKeys.confirmClientKey, [
			exRes.json().exchange_id,
			":",
			"hw-1",
		]).toString("base64");
		const confirmRes = await app.inject({
			method: "POST",
			url: "/api/auth/exchange/confirm",
			payload: { exchange_id: exRes.json().exchange_id, proof, device_id: "hw-1" },
		});
		const { accessToken, user } = container.security.decryptPayloadBufferWithKey(
			sessionKeys.apiEncKey,
			Buffer.from(confirmRes.json().encrypted_session, "base64"),
		);

		const hwidRes = await app.inject({
			method: "POST",
			url: "/api/admin/hwid_name",
			headers: { "x-bot-token": "bot-secret-token" },
			payload: { hwid: "hw-1", name: "Workstation" },
		});
		assert.equal(hwidRes.statusCode, 200);
		assert.equal(db.hwidNames.get("hw-1"), "Workstation");

		const trafficRes = await app.inject({
			method: "GET",
			url: "/api/admin/traffic",
			headers: { "x-bot-token": "bot-secret-token" },
		});
		assert.equal(trafficRes.statusCode, 200);
		assert.equal(trafficRes.json().users.length, 1);
		assert.equal(trafficRes.json().users[0].username, "charlie");

		const usersRes = await app.inject({
			method: "GET",
			url: "/api/admin/users",
			headers: { "x-bot-token": "bot-secret-token" },
		});
		assert.equal(usersRes.statusCode, 200);
		assert.equal(usersRes.json().users[0].id, user.id);

		const logoutRes = await app.inject({
			method: "POST",
			url: "/api/auth/logout",
			headers: { authorization: `Bearer ${accessToken}` },
		});
		assert.equal(logoutRes.statusCode, 200);
		assert.equal(await container.redis.get(`session:${user.id}`), null);
	} finally {
		await app.close();
	}
});

test("health and readiness probes verify dependencies, shutdown state, and restrict external access", async () => {
	const settings = createTestSettings();
	let dbUp = true;
	let redisUp = true;
	let shuttingDown = false;

	const db = {
		async query(sql) {
			if (sql.trim() === "SELECT 1" && !dbUp) {
				throw new Error("pg down");
			}
			return { rows: [] };
		},
	};
	const redis = {
		async ping() {
			if (!redisUp) throw new Error("redis down");
			return "PONG";
		},
	};

	const container = createContainer({ db, redis, settings });
	const app = createApp({
		container,
		logger: false,
		useCustomServerFactory: true,
		isShuttingDown: () => shuttingDown,
	});

	try {
		const address = await app.listen({ port: 0, host: "127.0.0.1" });
		const baseUrl = typeof address === "string" ? address : `http://127.0.0.1:${address.port}`;

		// 1. Direct loopback works on root /health and /ready even when IP whitelist is empty
		for (const path of ["/health", "/ready"]) {
			const res = await fetch(`${baseUrl}${path}`);
			assert.equal(res.status, 200, `expected 200 for ${path}`);
			const json = await res.json();
			assert.equal(json.status, "ok");
		}

		// /api/health and /api/ready are not probe bypasses and are not registered
		for (const path of ["/api/health", "/api/ready"]) {
			const res = await fetch(`${baseUrl}${path}`);
			assert.equal(res.status, 403);
			await assert.rejects(() =>
				fetch(`${baseUrl}${path}`, { headers: { "x-bot-token": "bot-secret-token" } }),
			);
		}

		// 2. Proxied request (x-forwarded-for without bot token) is dropped cleanly at HTTP factory level
		await assert.rejects(
			() =>
				new Promise((resolve, reject) => {
					const req = http.get(
						`${baseUrl}/ready`,
						{ headers: { "x-forwarded-for": "203.0.113.5" } },
						(res) => resolve(res.statusCode),
					);
					req.on("error", reject);
				}),
		);

		// 3. Valid x-bot-token bypasses x-forwarded-for restriction
		const botReadyRes = await fetch(`${baseUrl}/ready`, {
			headers: {
				"x-forwarded-for": "203.0.113.5",
				"x-bot-token": "bot-secret-token",
			},
		});
		assert.equal(botReadyRes.status, 200);

		// 4. DB / Redis failure flips /ready to 503 while /health stays 200
		dbUp = false;
		const dbDownReady = await fetch(`${baseUrl}/ready`);
		assert.equal(dbDownReady.status, 503);
		assert.deepEqual(await dbDownReady.json(), {
			status: "error",
			checks: { db: "error", redis: "ok" },
		});
		assert.equal((await fetch(`${baseUrl}/health`)).status, 200);

		dbUp = true;
		redisUp = false;
		const redisDownReady = await fetch(`${baseUrl}/ready`);
		assert.equal(redisDownReady.status, 503);
		assert.deepEqual(await redisDownReady.json(), {
			status: "error",
			checks: { db: "ok", redis: "error" },
		});

		// 5. Graceful shutdown flips both /health and /ready to 503
		redisUp = true;
		shuttingDown = true;
		assert.equal((await fetch(`${baseUrl}/health`)).status, 503);
		assert.equal((await fetch(`${baseUrl}/ready`)).status, 503);

		// 6. Docker bridge IP without proxy headers is authorized; public IPs or x-real-ip are rejected
		assert.equal(isLocalNetworkAddress("::ffff:172.18.0.1"), true);
		assert.equal(isLocalNetworkAddress("85.192.24.33"), false);
		assert.equal(
			isProbeAuthorized({ headers: {}, socket: { remoteAddress: "::ffff:172.18.0.1" } }, container.security),
			true,
		);
		assert.equal(
			isProbeAuthorized({ headers: { "x-real-ip": "85.192.24.33" }, socket: { remoteAddress: "::ffff:172.18.0.1" } }, container.security),
			false,
		);
		assert.equal(
			isProbeAuthorized({ headers: {}, socket: { remoteAddress: "85.192.24.33" } }, container.security),
			false,
		);
	} finally {
		await app.close();
	}
});

test("SSE /api/events sends unbuffered headers and delivers admin commands", async () => {
	const { app, container, settings } = await buildTestServer();
	let sseReq = null;
	try {
		const address = await app.listen({ port: 0, host: "127.0.0.1" });
		const baseUrl = typeof address === "string" ? address : `http://127.0.0.1:${address.port}`;
		const userId = "00000000-0000-0000-0000-000000000042";
		const token = container.security.signAccessToken({
			id: userId,
			username: "sse-user",
			deviceHash: container.security.hashDeviceId("hw-sse"),
		});

		const receivedChunks = [];
		let resolveCommand;
		const commandReceived = new Promise((resolve) => {
			resolveCommand = resolve;
		});
		let headers;
		await new Promise((resolve, reject) => {
			sseReq = http.get(
				`${baseUrl}/api/events`,
				{
					headers: {
						Authorization: `Bearer ${token}`,
						Origin: "http://tauri.localhost",
					},
				},
				(res) => {
					headers = res.headers;
					assert.equal(res.statusCode, 200);
					res.on("data", (chunk) => {
						receivedChunks.push(chunk.toString("utf8"));
						const combined = receivedChunks.join("");
						if (combined.includes('"connected"')) {
							resolve();
						}
						if (combined.includes('data: {"cmd":"find"}')) {
							resolveCommand();
						}
					});
					res.on("error", () => {});
				},
			);
			sseReq.on("error", reject);
		});

		assert.match(String(headers["content-type"]), /^text\/event-stream/i);
		assert.equal(headers["x-accel-buffering"], "no");
		assert.equal(headers["access-control-allow-origin"], "http://tauri.localhost");
		assert.equal(headers["access-control-allow-credentials"], "true");

		const cmdRes = await app.inject({
			method: "POST",
			url: "/api/admin/command",
			headers: { "x-bot-token": settings.botApiSecret },
			payload: { user_id: userId, command: "find" },
		});
		assert.equal(cmdRes.statusCode, 200);
		assert.deepEqual(cmdRes.json(), { status: "ok", delivered: 1 });

		await commandReceived;
	} finally {
		if (sseReq) {
			sseReq.destroy();
		}
		container.sseService.stop();
		await app.close();
	}
});

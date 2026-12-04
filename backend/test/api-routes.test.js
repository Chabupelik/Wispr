import test from "node:test";
import assert from "node:assert/strict";
import { loadSettings } from "../src/core/config.js";
import { createContainer } from "../src/core/container.js";
import { createApp } from "../src/main.js";

function createTestSettings() {
	return loadSettings({
		ROOT_DOMAIN: "example.test",
		JWT_SECRET: "super-secret-jwt-test-key",
		WISP_SALT: "super-secret-wisp-salt",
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

test("OTP generation, verification, encrypted payload hook, and HWID token refresh work end-to-end", async () => {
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
		assert.match(code, /^\d{6}$/);

		const verifyRes = await app.inject({
			method: "POST",
			url: "/api/auth/otp/verify",
			payload: { code, device_id: "hwid-1" },
		});
		assert.equal(verifyRes.statusCode, 200);
		const authData = verifyRes.json();
		assert.equal(authData.status, "ok");
		assert.ok(authData.accessToken);
		assert.ok(authData.refreshToken);
		assert.equal(db.deviceEvents.length, 1);
		assert.equal(db.deviceEvents[0].event_type, "login");

		// OTP cannot be replayed
		const replayRes = await app.inject({
			method: "POST",
			url: "/api/auth/otp/verify",
			payload: { code, device_id: "hwid-1" },
		});
		assert.equal(replayRes.statusCode, 400);

		// Encrypted payload via X-Encrypted-Payload: 1 (preValidation decrypt -> schema -> onSend encrypt)
		const encryptedReqBuf = container.security.encryptPayload({
			refresh_token: authData.refreshToken,
			device_id: "hwid-1",
		});
		const refreshRes = await app.inject({
			method: "POST",
			url: "/api/auth/refresh",
			headers: {
				"content-type": "application/octet-stream",
				"x-encrypted-payload": "1",
			},
			payload: encryptedReqBuf,
		});
		assert.equal(refreshRes.statusCode, 200);
		assert.equal(refreshRes.headers["x-encrypted-payload"], "1");
		const decryptedBody = container.security.decryptPayloadBuffer(refreshRes.rawPayload);
		assert.equal(decryptedBody.status, "ok");
		assert.ok(decryptedBody.accessToken);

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
		const verifyRes = await app.inject({
			method: "POST",
			url: "/api/auth/otp/verify",
			payload: { code: otpRes.json().code, device_id: "hw-1" },
		});
		const { accessToken, user } = verifyRes.json();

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

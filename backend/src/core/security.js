import crypto from "node:crypto";
import jwt from "jsonwebtoken";

/**
 * Cryptographic helpers for JWT auth, HWID hashing, per-session WISP HMACs, and AES-256-GCM.
 */
export class SecurityService {
	constructor(settings) {
		this.settings = settings;
	}

	hashDeviceId(deviceId) {
		return crypto
			.createHmac("sha256", this.settings.jwtSecret)
			.update(deviceId)
			.digest("hex");
	}

	verifyDeviceHash(deviceId, expectedHex) {
		if (!deviceId || !expectedHex) return false;
		const actualHex = this.hashDeviceId(deviceId);
		if (actualHex.length !== expectedHex.length) return false;
		try {
			return crypto.timingSafeEqual(
				Buffer.from(actualHex, "hex"),
				Buffer.from(expectedHex, "hex"),
			);
		} catch {
			return false;
		}
	}

	signAccessToken({ id, username, deviceHash }) {
		return jwt.sign({ id, username, deviceHash }, this.settings.jwtSecret, {
			expiresIn: this.settings.accessTokenTtl,
		});
	}

	signRefreshToken({ id, deviceHash }) {
		return jwt.sign({ id, deviceHash }, this.settings.jwtSecret, {
			expiresIn: this.settings.refreshTokenTtl,
		});
	}

	verifyJwt(token, options = undefined) {
		return jwt.verify(token, this.settings.jwtSecret, options);
	}

	isValidBotToken(token) {
		const secret = this.settings.botApiSecret;
		if (!token || !secret || typeof token !== "string") return false;
		if (token.length !== secret.length) return false;
		try {
			return crypto.timingSafeEqual(Buffer.from(token), Buffer.from(secret));
		} catch {
			return false;
		}
	}

	verifyWispSignatureWithKey(wispMacKey, token, timestampHeader, signatureHeader) {
		if (!wispMacKey || !Buffer.isBuffer(wispMacKey) || wispMacKey.length !== 32) {
			return { ok: false, reason: "Отсутствует сессионный ключ WISP" };
		}
		if (!timestampHeader || !signatureHeader) {
			return { ok: false, reason: "Отсутствует подпись или timestamp" };
		}
		const ts = Number(timestampHeader);
		if (!Number.isFinite(ts) || Number.isNaN(ts)) {
			return { ok: false, reason: "Некорректный timestamp (не число)" };
		}
		if (Math.abs(Date.now() / 1000 - ts) > 3600) {
			return { ok: false, reason: "Replay attack или истекший timestamp (разница > 3600с)" };
		}

		const expectedSignature = crypto
			.createHmac("sha256", wispMacKey)
			.update(`${token}:${timestampHeader}`)
			.digest("hex");

		if (
			typeof signatureHeader !== "string" ||
			signatureHeader.length !== expectedSignature.length
		) {
			return { ok: false, reason: "Невалидная длина подписи" };
		}

		try {
			const isValid = crypto.timingSafeEqual(
				Buffer.from(signatureHeader, "hex"),
				Buffer.from(expectedSignature, "hex"),
			);
			return isValid
				? { ok: true }
				: { ok: false, reason: "Невалидная HMAC подпись" };
		} catch {
			return { ok: false, reason: "Невалидный формат подписи" };
		}
	}

	decryptPayloadBufferWithKey(aesKey, rawBody) {
		if (!aesKey || !Buffer.isBuffer(aesKey) || aesKey.length !== 32) {
			throw new Error("Invalid AES-256-GCM key");
		}
		let data = rawBody;
		if (typeof data === "string") {
			data = Buffer.from(data, "utf-8");
		}
		if (!Buffer.isBuffer(data) || data.length < 28) {
			throw new Error("Invalid encrypted payload length");
		}
		const iv = data.subarray(0, 12);
		const authTag = data.subarray(data.length - 16);
		const ciphertext = data.subarray(12, data.length - 16);

		const decipher = crypto.createDecipheriv("aes-256-gcm", aesKey, iv);
		decipher.setAuthTag(authTag);
		const plaintext = Buffer.concat([decipher.update(ciphertext), decipher.final()]);
		return JSON.parse(plaintext.toString("utf-8"));
	}

	encryptPayloadWithKey(aesKey, payload) {
		if (!aesKey || !Buffer.isBuffer(aesKey) || aesKey.length !== 32) {
			throw new Error("Invalid AES-256-GCM key");
		}
		const iv = crypto.randomBytes(12);
		const cipher = crypto.createCipheriv("aes-256-gcm", aesKey, iv);
		const dataToEncrypt = typeof payload === "string" ? payload : JSON.stringify(payload);
		const ciphertext = Buffer.concat([
			cipher.update(Buffer.from(dataToEncrypt, "utf-8")),
			cipher.final(),
		]);
		const authTag = cipher.getAuthTag();
		return Buffer.concat([iv, ciphertext, authTag]);
	}
}

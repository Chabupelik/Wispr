import crypto from "node:crypto";
import { ed25519 } from "@noble/curves/ed25519.js";

const Point = ed25519.Point;
const ORDER = Point.Fn.ORDER;

const M_POINT = Point.fromHex("15cfd18e385952982b6a8f8c7854963b58e34388c8e6dae891db756481a02312");
const N_POINT = Point.fromHex("f04f2e7eb734b2a8f8b472eaf9c3c632576ac64aea650b496a8a20ff00e583c3");

const SIDE_A = 0x41; // 'A'
const SIDE_B = 0x42; // 'B'

export const SPAKE2_HKDF_SALT = Buffer.from("wispr-spake2-v1", "utf-8");

function bytesToBigIntBE(buf) {
	let n = 0n;
	for (const b of buf) {
		n = (n << 8n) | BigInt(b);
	}
	return n;
}

function bytesToBigIntLE(buf) {
	let n = 0n;
	for (let i = buf.length - 1; i >= 0; i--) {
		n = (n << 8n) | BigInt(buf[i]);
	}
	return n;
}

function sha256(data) {
	return crypto.createHash("sha256").update(data).digest();
}

function modOrder(n) {
	const r = n % ORDER;
	return r < 0n ? r + ORDER : r;
}

function scalarMult(point, scalar) {
	const s = modOrder(scalar);
	if (s === 0n) return Point.ZERO;
	return point.multiply(s);
}

/**
 * Matches Rust `spake2::Ed25519Group::hash_to_scalar`.
 */
export function passwordToScalar(password) {
	const pwBuf = Buffer.isBuffer(password) ? password : Buffer.from(String(password), "utf-8");
	const okm = Buffer.from(
		crypto.hkdfSync("sha256", pwBuf, Buffer.alloc(0), Buffer.from("SPAKE2 pw", "utf-8"), 48),
	);
	return modOrder(bytesToBigIntBE(okm));
}

export function randomScalar() {
	// 64 uniform bytes mod ORDER avoids modulo bias identically to dalek::Scalar::random.
	while (true) {
		const wide = crypto.randomBytes(64);
		const s = modOrder(bytesToBigIntLE(wide));
		if (s !== 0n) return s;
	}
}

export function scalarFromBytesLE(bytes) {
	return modOrder(bytesToBigIntLE(bytes));
}

/**
 * Matches `spake2::ed25519::hash_ab`.
 */
export function hashTranscriptAB(passwordBuf, idABuf, idBBuf, firstMsg32, secondMsg32, keyBytes32) {
	const transcript = Buffer.concat([
		sha256(passwordBuf),
		sha256(idABuf),
		sha256(idBBuf),
		firstMsg32,
		secondMsg32,
		keyBytes32,
	]);
	return sha256(transcript);
}

function decodePeerMessage(msgBuf, expectedSide) {
	const buf = Buffer.isBuffer(msgBuf) ? msgBuf : Buffer.from(msgBuf);
	if (buf.length !== 33) {
		throw new Error("Invalid SPAKE2 message length");
	}
	if (buf[0] !== expectedSide) {
		throw new Error("Unexpected SPAKE2 side prefix");
	}
	const pointBytes = buf.subarray(1, 33);
	const point = Point.fromBytes(pointBytes);
	if (point.equals(Point.ZERO) || point.isSmallOrder()) {
		throw new Error("Invalid inbound SPAKE2 point");
	}
	return { point, pointBytes };
}

/**
 * Server-side SPAKE2 (Role B) exchange matching RustCrypto `spake2::<Ed25519Group>`.
 */
export function runSpake2ServerB({
	password,
	idA,
	idB,
	inboundMsgA,
	scalarB = null,
}) {
	const pwBuf = Buffer.isBuffer(password) ? password : Buffer.from(String(password), "utf-8");
	const idABuf = Buffer.isBuffer(idA) ? idA : Buffer.from(String(idA), "utf-8");
	const idBBuf = Buffer.isBuffer(idB) ? idB : Buffer.from(String(idB), "utf-8");

	const pwScalar = passwordToScalar(pwBuf);
	const y = scalarB !== null ? modOrder(scalarB) : randomScalar();

	const yPoint = scalarMult(Point.BASE, y).add(scalarMult(N_POINT, pwScalar));
	const yPointBytes = Buffer.from(yPoint.toBytes());
	const outboundMsgB = Buffer.concat([Buffer.from([SIDE_B]), yPointBytes]);

	const { point: xPoint, pointBytes: xPointBytes } = decodePeerMessage(inboundMsgA, SIDE_A);

	// K = (X - M * pw) * y
	const unblinding = scalarMult(M_POINT, modOrder(-pwScalar));
	const peerEphemeral = xPoint.add(unblinding);
	if (peerEphemeral.equals(Point.ZERO) || peerEphemeral.isSmallOrder()) {
		throw new Error("Invalid ephemeral SPAKE2 point");
	}

	const keyElement = scalarMult(peerEphemeral, y);
	if (keyElement.equals(Point.ZERO) || keyElement.isSmallOrder()) {
		throw new Error("Degenerate SPAKE2 shared element");
	}
	const keyBytes = Buffer.from(keyElement.toBytes());

	const masterKey = hashTranscriptAB(pwBuf, idABuf, idBBuf, xPointBytes, yPointBytes, keyBytes);
	return {
		outboundMsgB,
		masterKey,
	};
}

/**
 * Derives separated 256-bit keys for confirmation MACs, API encryption, and WISP tunnel.
 */
export function deriveSpake2SessionKeys(masterKey) {
	const ikm = Buffer.isBuffer(masterKey) ? masterKey : Buffer.from(masterKey);
	const expand = (info) =>
		Buffer.from(crypto.hkdfSync("sha256", ikm, SPAKE2_HKDF_SALT, Buffer.from(info, "utf-8"), 32));

	return {
		confirmClientKey: expand("confirm-client"),
		confirmServerKey: expand("confirm-server"),
		apiEncKey: expand("api-aes-gcm"),
		wispEncKey: expand("wisp-aes-gcm"),
		wispMacKey: expand("wisp-hmac"),
	};
}

export function computeProofHmac(key32, parts) {
	const mac = crypto.createHmac("sha256", key32);
	for (const part of parts) {
		const buf = Buffer.isBuffer(part) ? part : Buffer.from(String(part), "utf-8");
		mac.update(buf);
	}
	return mac.digest();
}

export function verifyProofHmac(key32, parts, expectedHexOrBuf) {
	const actual = computeProofHmac(key32, parts);
	const expected = Buffer.isBuffer(expectedHexOrBuf)
		? expectedHexOrBuf
		: Buffer.from(String(expectedHexOrBuf), "base64");
	if (actual.length !== expected.length) return false;
	return crypto.timingSafeEqual(actual, expected);
}

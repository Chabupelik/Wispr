import test from "node:test";
import assert from "node:assert/strict";
import {
	computeProofHmac,
	deriveSpake2SessionKeys,
	passwordToScalar,
	runSpake2ServerB,
	scalarFromBytesLE,
	verifyProofHmac,
} from "../src/core/spake2.js";
import { ed25519 } from "@noble/curves/ed25519.js";

function decimalToLeBytes32(decStr) {
	let n = BigInt(decStr);
	const out = Buffer.alloc(32);
	for (let i = 0; i < 32; i++) {
		out[i] = Number(n & 0xffn);
		n >>= 8n;
	}
	return out;
}

test("Node SPAKE2 matches RustCrypto spake2 v0.4 Ed25519Group test_asymmetric vector", () => {
	// Vectors verbatim from Rust `spake2-0.4.0/src/lib.rs::tests::test_asymmetric`
	const scalarB = scalarFromBytesLE(
		decimalToLeBytes32("7002393159576182977806091886122272758628412261510164356026361256515836884383"),
	);
	const msgA = Buffer.from(
		"416fc960df73c9cf8ed7198b0c9534e2e96a5984bfc5edc023fd24dacf371f2af9",
		"hex",
	);
	const expectedMsgB =
		"42354e97b88406922b1df4bea1d7870f17aed3dba7c720b313edae315b00959309";
	const expectedKey =
		"712295de7219c675ddd31942184aa26e0a957cf216bc230d165b215047b520c1";

	const pwScalar = passwordToScalar("password");
	assert.equal(
		pwScalar,
		scalarFromBytesLE(
			decimalToLeBytes32("3515301705789368674385125653994241092664323519848410154015274772661223168839"),
		),
	);

	const { outboundMsgB, masterKey } = runSpake2ServerB({
		password: "password",
		idA: "idA",
		idB: "idB",
		inboundMsgA: msgA,
		scalarB,
	});

	assert.equal(outboundMsgB.toString("hex"), expectedMsgB);
	assert.equal(masterKey.toString("hex"), expectedKey);
});

test("SPAKE2 rejects small-subgroup and invalid length points", () => {
	const identityPointMsg = Buffer.concat([Buffer.from([0x41]), Buffer.from(ed25519.Point.ZERO.toBytes())]);
	assert.throws(() =>
		runSpake2ServerB({
			password: "password",
			idA: "idA",
			idB: "idB",
			inboundMsgA: identityPointMsg,
		}),
	);

	assert.throws(() =>
		runSpake2ServerB({
			password: "password",
			idA: "idA",
			idB: "idB",
			inboundMsgA: Buffer.alloc(10),
		}),
	);

	// Cancelled blinding (X = M * pw => peerEphemeral == ZERO)
	const mPoint = ed25519.Point.fromHex("15cfd18e385952982b6a8f8c7854963b58e34388c8e6dae891db756481a02312");
	const mPw = mPoint.multiply(passwordToScalar("password"));
	assert.throws(() =>
		runSpake2ServerB({
			password: "password",
			idA: "idA",
			idB: "idB",
			inboundMsgA: Buffer.concat([Buffer.from([0x41]), Buffer.from(mPw.toBytes())]),
		}),
	);
});

test("deriveSpake2SessionKeys produces independent 32-byte keys and confirmation HMAC verifies", () => {
	const masterKey = Buffer.from(
		"712295de7219c675ddd31942184aa26e0a957cf216bc230d165b215047b520c1",
		"hex",
	);
	const keys = deriveSpake2SessionKeys(masterKey);
	assert.equal(keys.confirmClientKey.length, 32);
	assert.equal(keys.confirmServerKey.length, 32);
	assert.equal(keys.apiEncKey.length, 32);
	assert.equal(keys.wispEncKey.length, 32);
	assert.equal(keys.wispMacKey.length, 32);

	const unique = new Set(Object.values(keys).map((k) => k.toString("hex")));
	assert.equal(unique.size, 5);

	const mac = computeProofHmac(keys.confirmClientKey, ["ex-1", ":", "hw-1"]);
	assert.equal(verifyProofHmac(keys.confirmClientKey, ["ex-1", ":", "hw-1"], mac), true);
	assert.equal(verifyProofHmac(keys.confirmClientKey, ["ex-1", ":", "hw-2"], mac), false);
});

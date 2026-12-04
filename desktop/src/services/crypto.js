import { invoke } from '@tauri-apps/api/core';

function bytesToBase64(bytes) {
    let binary = '';
    const chunkSize = 0x8000;
    for (let i = 0; i < bytes.length; i += chunkSize) {
        binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunkSize));
    }
    return btoa(binary);
}

function base64ToBytes(b64) {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) {
        out[i] = bin.charCodeAt(i);
    }
    return out;
}

/**
 * Encrypts JSON payloads inside Rust `SessionCryptoManager` using the SPAKE2-derived
 * session API key. Returns `null` prior to login (pre-auth telemetry stays TLS-protected).
 */
export async function encryptPayload(dataObj) {
    const res = await invoke('crypto_encrypt_json', {
        payloadJson: JSON.stringify(dataObj),
    });
    if (!res) {
        return null;
    }
    return {
        sessionUid: res.session_uid,
        bytes: base64ToBytes(res.data_b64),
    };
}

/**
 * Decrypts binary AES-256-GCM responses inside Rust `SessionCryptoManager`.
 */
export async function decryptPayload(payloadBuffer) {
    const dataB64 = bytesToBase64(new Uint8Array(payloadBuffer));
    const jsonText = await invoke('crypto_decrypt_b64', { dataB64 });
    return JSON.parse(jsonText);
}

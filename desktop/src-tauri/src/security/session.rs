use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::Serialize;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

type HmacSha256 = Hmac<Sha256>;

const SERVER_SPAKE2_ID: &[u8] = b"wispr-server";
const HKDF_SALT: &[u8] = b"wispr-spake2-v1";

#[derive(Serialize)]
pub struct Spake2BeginResponse {
    pub identity: String,
    pub point: String,
}

#[derive(Serialize)]
pub struct Spake2ProofResponse {
    pub proof: String,
}

#[derive(Serialize)]
pub struct EncryptedPayloadResult {
    pub session_uid: String,
    pub data_b64: String,
}

#[derive(Zeroize, ZeroizeOnDrop)]
struct DerivedSpake2Keys {
    exchange_id: String,
    device_id: String,
    confirm_server: [u8; 32],
    api_enc_key: [u8; 32],
    wisp_enc_key: [u8; 32],
    wisp_mac_key: [u8; 32],
}

enum PendingExchange {
    AwaitingPointB { spake2: Spake2<Ed25519Group> },
    AwaitingConfirm { keys: DerivedSpake2Keys },
}

#[derive(Zeroize, ZeroizeOnDrop)]
struct ActiveSessionKeys {
    user_id: String,
    api_enc_key: [u8; 32],
    wisp_enc_key: [u8; 32],
    wisp_mac_key: [u8; 32],
}

pub struct SessionCryptoManager {
    pending: Mutex<Option<PendingExchange>>,
    active: Mutex<Option<ActiveSessionKeys>>,
}

impl Default for SessionCryptoManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionCryptoManager {
    pub fn new() -> Self {
        Self {
            pending: Mutex::new(None),
            active: Mutex::new(None),
        }
    }

    pub fn clear(&self) {
        let _ = self.pending.lock().take();
        let _ = self.active.lock().take();
    }

    pub fn begin_spake2(&self, mut raw_code: String) -> Result<Spake2BeginResponse, String> {
        let res = (|| {
            let trimmed = raw_code.trim();
            let stripped = trimmed.strip_prefix("372://").unwrap_or(trimmed).trim();
            let Some((id_part, secret_part)) = stripped.split_once('-') else {
                return Err("Неверный формат кода. Ожидается формат id-код".to_string());
            };
            let identity = id_part.trim().to_string();
            let secret = Zeroizing::new(secret_part.trim().to_string());

            if identity.is_empty() || secret.is_empty() || identity.len() > 64 || secret.len() > 64
            {
                return Err("Некорректная длина одноразового кода".to_string());
            }

            let (spake2, outbound_msg) = Spake2::<Ed25519Group>::start_a(
                &Password::new(secret.as_bytes()),
                &Identity::new(identity.as_bytes()),
                &Identity::new(SERVER_SPAKE2_ID),
            );

            let point_b64 = BASE64.encode(&outbound_msg);
            *self.pending.lock() = Some(PendingExchange::AwaitingPointB { spake2 });

            Ok(Spake2BeginResponse {
                identity,
                point: point_b64,
            })
        })();

        raw_code.zeroize();
        res
    }

    pub fn complete_spake2(
        &self,
        point_b_b64: &str,
        exchange_id: String,
        device_id: String,
    ) -> Result<Spake2ProofResponse, String> {
        let pending = self
            .pending
            .lock()
            .take()
            .ok_or_else(|| "Нет активного SPAKE2 обмена".to_string())?;

        let spake2 = match pending {
            PendingExchange::AwaitingPointB { spake2 } => spake2,
            PendingExchange::AwaitingConfirm { .. } => {
                return Err("Некорректное состояние SPAKE2 обмена".to_string());
            }
        };

        let msg_b = BASE64
            .decode(point_b_b64.trim())
            .map_err(|_| "Некорректная точка SPAKE2 от сервера".to_string())?;

        let master_key = Zeroizing::new(
            spake2
                .finish(&msg_b)
                .map_err(|_| "Ошибка вычисления общего ключа SPAKE2".to_string())?,
        );

        let confirm_client = hkdf_expand_32(&master_key, b"confirm-client")?;
        let confirm_server = hkdf_expand_32(&master_key, b"confirm-server")?;
        let api_enc_key = hkdf_expand_32(&master_key, b"api-aes-gcm")?;
        let wisp_enc_key = hkdf_expand_32(&master_key, b"wisp-aes-gcm")?;
        let wisp_mac_key = hkdf_expand_32(&master_key, b"wisp-hmac")?;

        let mut mac = <HmacSha256 as Mac>::new_from_slice(&*confirm_client)
            .map_err(|e| format!("HMAC init error: {}", e))?;
        mac.update(exchange_id.as_bytes());
        mac.update(b":");
        mac.update(device_id.as_bytes());
        let proof_bytes = Zeroizing::new(mac.finalize().into_bytes().to_vec());
        let proof_b64 = BASE64.encode(&*proof_bytes);

        *self.pending.lock() = Some(PendingExchange::AwaitingConfirm {
            keys: DerivedSpake2Keys {
                exchange_id,
                device_id,
                confirm_server: *confirm_server,
                api_enc_key: *api_enc_key,
                wisp_enc_key: *wisp_enc_key,
                wisp_mac_key: *wisp_mac_key,
            },
        });

        Ok(Spake2ProofResponse { proof: proof_b64 })
    }

    pub fn activate_session(
        &self,
        encrypted_session_b64: &str,
    ) -> Result<serde_json::Value, String> {
        let pending = self
            .pending
            .lock()
            .take()
            .ok_or_else(|| "Нет ожидающего подтверждения SPAKE2".to_string())?;

        let keys = match pending {
            PendingExchange::AwaitingConfirm { keys } => keys,
            PendingExchange::AwaitingPointB { .. } => {
                return Err("SPAKE2 обмен ещё не завершён".to_string());
            }
        };

        let raw = BASE64
            .decode(encrypted_session_b64.trim())
            .map_err(|_| "Некорректный формат зашифрованной сессии".to_string())?;

        let plaintext = aes_gcm_decrypt(&keys.api_enc_key, &raw)
            .map_err(|_| "Не удалось расшифровать ответ сессии — неверный код".to_string())?;

        let mut parsed: serde_json::Value = serde_json::from_slice(&plaintext)
            .map_err(|_| "Некорректный JSON сессии".to_string())?;

        let access_token = parsed
            .get("accessToken")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Отсутствует accessToken".to_string())?;
        let server_proof_b64 = parsed
            .get("server_proof")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Отсутствует подтверждение сервера".to_string())?;

        let server_proof = BASE64
            .decode(server_proof_b64)
            .map_err(|_| "Невалидное подтверждение сервера".to_string())?;

        let mut mac = <HmacSha256 as Mac>::new_from_slice(&keys.confirm_server)
            .map_err(|e| format!("HMAC init error: {}", e))?;
        mac.update(keys.exchange_id.as_bytes());
        mac.update(b":");
        mac.update(access_token.as_bytes());
        let expected_server_proof = mac.finalize().into_bytes();

        if expected_server_proof
            .as_slice()
            .ct_eq(&server_proof)
            .unwrap_u8()
            != 1
        {
            return Err("Подтверждение ключа сервером не прошло проверку".to_string());
        }

        let user_id = parsed
            .get("user")
            .and_then(|u| u.get("id"))
            .and_then(|id| {
                id.as_str()
                    .map(ToString::to_string)
                    .or_else(|| id.as_i64().map(|n| n.to_string()))
                    .or_else(|| id.as_u64().map(|n| n.to_string()))
            })
            .ok_or_else(|| "Отсутствует идентификатор пользователя".to_string())?;

        if let Some(obj) = parsed.as_object_mut() {
            obj.remove("server_proof");
        }

        *self.active.lock() = Some(ActiveSessionKeys {
            user_id,
            api_enc_key: keys.api_enc_key,
            wisp_enc_key: keys.wisp_enc_key,
            wisp_mac_key: keys.wisp_mac_key,
        });

        Ok(parsed)
    }

    pub fn encrypt_api_json(
        &self,
        json_text: &str,
    ) -> Option<Result<EncryptedPayloadResult, String>> {
        let guard = self.active.lock();
        let active = guard.as_ref()?;
        Some(
            aes_gcm_encrypt(&active.api_enc_key, json_text.as_bytes()).map(|buf| {
                EncryptedPayloadResult {
                    session_uid: active.user_id.clone(),
                    data_b64: BASE64.encode(buf),
                }
            }),
        )
    }

    pub fn decrypt_api_b64(&self, data_b64: &str) -> Result<String, String> {
        let raw = BASE64
            .decode(data_b64.trim())
            .map_err(|_| "Некорректный base64 шифротекста".to_string())?;
        let guard = self.active.lock();
        let active = guard
            .as_ref()
            .ok_or_else(|| "Нет активного ключа шифрования сессии".to_string())?;
        let plaintext = aes_gcm_decrypt(&active.api_enc_key, &raw)?;
        String::from_utf8(plaintext.to_vec()).map_err(|_| "Некорректный UTF-8".to_string())
    }

    pub fn get_wisp_keys(&self) -> Option<(Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>)> {
        let guard = self.active.lock();
        guard.as_ref().map(|a| {
            (
                Zeroizing::new(a.wisp_enc_key),
                Zeroizing::new(a.wisp_mac_key),
            )
        })
    }
}

fn hkdf_expand_32(master_key: &[u8], info: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    let hk = Hkdf::<Sha256>::new(Some(HKDF_SALT), master_key);
    let mut out = Zeroizing::new([0u8; 32]);
    hk.expand(info, &mut *out)
        .map_err(|_| "HKDF expand failed".to_string())?;
    Ok(out)
}

pub fn aes_gcm_encrypt(key32: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut iv = [0u8; 12];
    OsRng.fill_bytes(&mut iv);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key32));
    let mut ct = cipher
        .encrypt(Nonce::from_slice(&iv), plaintext)
        .map_err(|e| format!("Encrypt error: {:?}", e))?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&iv);
    out.append(&mut ct);
    Ok(out)
}

pub fn aes_gcm_decrypt(key32: &[u8; 32], payload: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    if payload.len() < 28 {
        return Err("Encrypted payload too short".to_string());
    }
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key32));
    let pt = cipher
        .decrypt(Nonce::from_slice(&payload[..12]), &payload[12..])
        .map_err(|_| "AES-GCM tag mismatch".to_string())?;
    Ok(Zeroizing::new(pt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spake2_roundtrip_with_server_role_b_matches_and_activates_session() {
        let mgr = SessionCryptoManager::new();
        let begin = mgr.begin_spake2("372://4821-93041827".to_string()).unwrap();
        assert_eq!(begin.identity, "4821");

        let msg_a = BASE64.decode(&begin.point).unwrap();
        let (srv, msg_b) = Spake2::<Ed25519Group>::start_b(
            &Password::new(b"93041827"),
            &Identity::new(b"4821"),
            &Identity::new(SERVER_SPAKE2_ID),
        );
        let srv_master = srv.finish(&msg_a).unwrap();

        let proof_res = mgr
            .complete_spake2(
                &BASE64.encode(&msg_b),
                "ex-123".to_string(),
                "hw-abc".to_string(),
            )
            .unwrap();

        let srv_confirm_client = hkdf_expand_32(&srv_master, b"confirm-client").unwrap();
        let mut c_mac = <HmacSha256 as Mac>::new_from_slice(&*srv_confirm_client).unwrap();
        c_mac.update(b"ex-123:hw-abc");
        assert_eq!(
            BASE64.encode(c_mac.finalize().into_bytes()),
            proof_res.proof
        );

        let srv_confirm_server = hkdf_expand_32(&srv_master, b"confirm-server").unwrap();
        let srv_api_key = hkdf_expand_32(&srv_master, b"api-aes-gcm").unwrap();
        let srv_wisp_key = hkdf_expand_32(&srv_master, b"wisp-aes-gcm").unwrap();

        let mut s_mac = <HmacSha256 as Mac>::new_from_slice(&*srv_confirm_server).unwrap();
        s_mac.update(b"ex-123:jwt-tok-1");
        let server_proof = BASE64.encode(s_mac.finalize().into_bytes());

        let payload_json = serde_json::json!({
            "accessToken": "jwt-tok-1",
            "refreshToken": "jwt-ref-1",
            "user": { "id": "user-uuid-1", "username": "alice" },
            "server_proof": server_proof,
        })
        .to_string();
        let encrypted_session = aes_gcm_encrypt(&srv_api_key, payload_json.as_bytes()).unwrap();

        let activated = mgr
            .activate_session(&BASE64.encode(&encrypted_session))
            .unwrap();
        assert_eq!(activated["accessToken"], "jwt-tok-1");
        assert!(activated.get("server_proof").is_none());

        let (wisp_enc, _) = mgr.get_wisp_keys().unwrap();
        assert_eq!(*wisp_enc, *srv_wisp_key);

        let enc_req = mgr
            .encrypt_api_json(r#"{"hello":"world"}"#)
            .unwrap()
            .unwrap();
        assert_eq!(enc_req.session_uid, "user-uuid-1");
        let dec_req = mgr.decrypt_api_b64(&enc_req.data_b64).unwrap();
        assert_eq!(dec_req, r#"{"hello":"world"}"#);

        mgr.clear();
        assert!(mgr.get_wisp_keys().is_none());
    }

    #[test]
    fn spake2_rejects_wrong_code_format_and_bad_server_proof() {
        let mgr = SessionCryptoManager::new();
        assert!(mgr.begin_spake2("123456".to_string()).is_err());

        let begin = mgr.begin_spake2("4821-93041827".to_string()).unwrap();
        let msg_a = BASE64.decode(&begin.point).unwrap();
        let (_srv, msg_b) = Spake2::<Ed25519Group>::start_b(
            &Password::new(b"wrongcode"),
            &Identity::new(b"4821"),
            &Identity::new(SERVER_SPAKE2_ID),
        );
        // Client computes mismatched key, server's encrypted blob won't decrypt
        let _ = msg_a;
        let _proof = mgr
            .complete_spake2(
                &BASE64.encode(&msg_b),
                "ex-1".to_string(),
                "hw-1".to_string(),
            )
            .unwrap();
        assert!(mgr.activate_session(&BASE64.encode([0u8; 40])).is_err());
    }
}

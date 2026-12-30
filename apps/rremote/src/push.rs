//! Web push, as far as sending needs it: a message encrypted so that only the
//! phone can read it (RFC 8291, one record of RFC 8188), and the signature that
//! says it comes from the same sender the phone subscribed to (RFC 8292). The
//! browser's push service, Google's for Chrome, passes the message on and sees
//! when one is sent and to which phone, never what it says.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use ring::{aead, agreement, hkdf};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A push service takes at most 4096 bytes: the header, the text, a byte that
/// ends it and the seal's 16.
const RECORD: usize = 4096;
const HEADER: usize = 16 + 4 + 1 + PUBLIC_KEY;
const LONGEST: usize = RECORD - HEADER - 1 - 16;
const PUBLIC_KEY: usize = 65;

/// How long one signature is good for. The standard allows a day.
const SIGNED_FOR: u64 = 12 * 60 * 60;

/// The standard asks for a way to reach the sender. This says nothing about
/// whose PC it is, which a mail address would.
const CONTACT: &str = "mailto:rremote@example.com";

/// The push services of the browsers a phone may have. The address comes from
/// the page, so without this list a request could make this PC call any other.
const SERVICES: [&str; 2] = ["fcm.googleapis.com", "updates.push.services.mozilla.com"];
const SERVICE_FAMILIES: [&str; 2] = [".push.apple.com", ".notify.windows.com"];

/// Where a phone is reached and what its messages are encrypted with, as the
/// browser's `PushSubscription` writes itself in JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: Keys,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    pub p256dh: String,
    pub auth: String,
}

impl Subscription {
    /// Checks what a page sent before anything is kept or called.
    pub fn check(&self) -> Result<(), String> {
        service(&self.endpoint)?;
        self.keys.read().map(|_| ())
    }
}

impl Keys {
    fn read(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        let public = decode(&self.p256dh).filter(|key| key.len() == PUBLIC_KEY && key[0] == 4);
        let secret = decode(&self.auth).filter(|secret| secret.len() == 16);
        public.zip(secret).ok_or_else(|| "The browser's keys for notifications cannot be read.".to_owned())
    }
}

/// The host of a push service's address, if it is one of those known.
fn service(endpoint: &str) -> Result<&str, String> {
    let host = endpoint.strip_prefix("https://").and_then(|rest| rest.split_once('/')).map(|(host, _)| host);
    let host = host.ok_or("The browser gave no address for notifications.")?;
    // Anything but a plain name, such as a port or user:password@, is not one either.
    let known = SERVICES.contains(&host)
        || SERVICE_FAMILIES.iter().any(|family| host.ends_with(family))
            && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'));
    if known { Ok(host) } else { Err(format!("rRemote does not know the push service {host}.")) }
}

/// The key that signs every message. A phone's subscription holds only for the
/// key it was made with, so it is kept.
pub struct Signer {
    pair: EcdsaKeyPair,
}

impl Signer {
    /// A new key, as the text `read` takes.
    pub fn generate() -> String {
        let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
            .expect("the system gives random bytes");
        encode(key.as_ref())
    }

    pub fn read(key: &str) -> Option<Self> {
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &decode(key)?, &SystemRandom::new()).ok()?;
        Some(Self { pair })
    }

    /// What the page subscribes with.
    pub fn public_key(&self) -> String {
        encode(self.pair.public_key().as_ref())
    }

    /// The `Authorization` header for a message to `endpoint`; `now` in Unix seconds.
    pub fn authorization(&self, endpoint: &str, now: u64) -> Result<String, String> {
        let claims = json!({
            "aud": format!("https://{}", service(endpoint)?),
            "exp": now + SIGNED_FOR,
            "sub": CONTACT,
        });
        let header = json!({"typ": "JWT", "alg": "ES256"});
        let signed = format!("{}.{}", encode(header.to_string()), encode(claims.to_string()));
        let signature = self.pair.sign(&SystemRandom::new(), signed.as_bytes()).map_err(|_| "could not sign")?;
        Ok(format!("vapid t={signed}.{}, k={}", encode(signature), self.public_key()))
    }
}

/// `message` as the body of a request to the phone's push service.
pub fn encrypt(keys: &Keys, message: &[u8]) -> Result<Vec<u8>, String> {
    let (phone, secret) = keys.read()?;
    let random = SystemRandom::new();
    let mut salt = [0; 16];
    random.fill(&mut salt).map_err(|_| "no random bytes")?;
    // A key of its own for each message.
    let private =
        agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &random).map_err(|_| "no random bytes")?;
    let public = private.compute_public_key().map_err(|_| "no key")?;
    let phones = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &phone);
    agreement::agree_ephemeral(private, &phones, |shared| {
        let (key, nonce) = derive(shared, &secret, &phone, public.as_ref(), &salt);
        seal(key, nonce, &salt, public.as_ref(), message)
    })
    .map_err(|_| "The browser's keys for notifications are not a key.".to_owned())?
}

/// The key and nonce of the one record, from the secret both sides reach.
fn derive(shared: &[u8], secret: &[u8], phone: &[u8], sender: &[u8], salt: &[u8]) -> ([u8; 16], [u8; 12]) {
    let input: [u8; 32] = expand(secret, shared, &[b"WebPush: info\0", phone, sender]);
    (expand(salt, &input, &[b"Content-Encoding: aes128gcm\0"]), expand(salt, &input, &[b"Content-Encoding: nonce\0"]))
}

fn expand<const N: usize>(salt: &[u8], input: &[u8], info: &[&[u8]]) -> [u8; N] {
    struct Length(usize);
    impl hkdf::KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    let mut output = [0; N];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(input)
        .expand(info, Length(N))
        .and_then(|key| key.fill(&mut output))
        .expect("the lengths asked for here are short");
    output
}

fn seal(key: [u8; 16], nonce: [u8; 12], salt: &[u8], sender: &[u8], message: &[u8]) -> Result<Vec<u8>, String> {
    if message.len() > LONGEST {
        return Err(format!("a message of {} bytes is too long to push", message.len()));
    }
    let mut sealed = message.to_vec();
    sealed.push(2); // the last record
    let key = aead::UnboundKey::new(&aead::AES_128_GCM, &key).map_err(|_| "no key")?;
    aead::LessSafeKey::new(key)
        .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut sealed)
        .map_err(|_| "could not encrypt")?;
    let mut body = Vec::with_capacity(HEADER + sealed.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&(RECORD as u32).to_be_bytes());
    body.push(sender.len() as u8);
    body.extend_from_slice(sender);
    body.extend_from_slice(&sealed);
    Ok(body)
}

fn encode(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn decode(text: &str) -> Option<Vec<u8>> {
    // Some browsers pad it.
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The phone of RFC 8291's example, at Google's push service.
    pub fn phone(name: &str) -> Subscription {
        Subscription {
            endpoint: format!("https://fcm.googleapis.com/fcm/send/{name}"),
            keys: Keys { p256dh: PHONE.into(), auth: "BTBZMqHH6r4Tts7J_aSIgg".into() },
        }
    }

    const PHONE: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";

    #[test]
    fn a_message_is_encrypted_as_the_standards_example() {
        let bytes = |text: &str| decode(text).unwrap();
        let shared = bytes("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
        let sender = bytes("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8");
        let salt = bytes("DGv6ra1nlYgDCS1FRnbzlw");
        let (key, nonce) = derive(&shared, &bytes("BTBZMqHH6r4Tts7J_aSIgg"), &bytes(PHONE), &sender, &salt);
        assert_eq!((encode(key), encode(nonce)), ("oIhVW04MRdy2XN9CiKLxTg".into(), "4h_95klXJ5E_qnoN".into()));
        let body = seal(key, nonce, &salt, &sender, b"When I grow up, I want to be a watermelon").unwrap();
        let header = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
        let sealed = "8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ";
        assert_eq!(body, [bytes(header), bytes(sealed)].concat());
    }

    #[test]
    fn only_the_phone_can_open_its_message() {
        let random = SystemRandom::new();
        let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &random).unwrap();
        let public = private.compute_public_key().unwrap();
        let secret = [7; 16];
        let keys = Keys { p256dh: encode(public.as_ref()), auth: encode(secret) };
        let body = encrypt(&keys, "سلام".as_bytes()).unwrap();
        let (salt, sender) = (&body[..16], &body[21..HEADER]);
        let senders = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, sender);
        let (key, nonce) = agreement::agree_ephemeral(private, &senders, |shared| {
            derive(shared, &secret, public.as_ref(), sender, salt)
        })
        .unwrap();
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).unwrap());
        let mut sealed = body[HEADER..].to_vec();
        let nonce = aead::Nonce::assume_unique_for_key(nonce);
        assert_eq!(key.open_in_place(nonce, aead::Aad::empty(), &mut sealed).unwrap(), "سلام\u{2}".as_bytes());
    }

    #[test]
    fn a_message_fills_a_record_and_no_more() {
        let keys = phone("a").keys;
        assert_eq!(encrypt(&keys, &[b'x'; LONGEST]).unwrap().len(), RECORD);
        assert!(encrypt(&keys, &[b'x'; LONGEST + 1]).is_err());
    }

    #[test]
    fn a_message_is_signed_for_the_phones_push_service() {
        let key = Signer::generate();
        let signer = Signer::read(&key).unwrap();
        let header = signer.authorization(&phone("a").endpoint, 1000).unwrap();
        let (token, public) = header.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        assert_eq!(public, Signer::read(&key).unwrap().public_key());
        let (signed, signature) = token.rsplit_once('.').unwrap();
        ring::signature::UnparsedPublicKey::new(
            &ring::signature::ECDSA_P256_SHA256_FIXED,
            URL_SAFE_NO_PAD.decode(public).unwrap(),
        )
        .verify(signed.as_bytes(), &decode(signature).unwrap())
        .unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&decode(signed.split_once('.').unwrap().1).unwrap()).unwrap();
        assert_eq!((&claims["aud"], &claims["exp"]), (&json!("https://fcm.googleapis.com"), &json!(1000 + SIGNED_FOR)));
    }

    #[test]
    fn only_the_browsers_push_services_are_called() {
        let at = |endpoint: &str| Subscription { endpoint: endpoint.into(), ..phone("a") }.check();
        assert_eq!(at("https://fcm.googleapis.com/fcm/send/abc"), Ok(()));
        assert_eq!(at("https://updates.push.services.mozilla.com/wpush/v2/abc"), Ok(()));
        assert_eq!(at("https://web.push.apple.com/abc"), Ok(()));
        for other in [
            "http://fcm.googleapis.com/x",
            "https://fcm.googleapis.com",
            "https://fcm.googleapis.com:8080/x",
            "https://fcm.googleapis.com@evil.example/x",
            "https://evil.example/?.push.apple.com/",
            "https://evil.example#.push.apple.com/",
            "https://evil.example/fcm.googleapis.com",
            "https://127.0.0.1/x",
            "",
        ] {
            assert!(at(other).is_err(), "{other}");
        }
    }

    #[test]
    fn keys_that_are_none_are_refused() {
        let with = |p256dh: &str, auth: &str| {
            Subscription { keys: Keys { p256dh: p256dh.into(), auth: auth.into() }, ..phone("a") }.check()
        };
        assert_eq!(with(&format!("{PHONE}="), "BTBZMqHH6r4Tts7J_aSIgg=="), Ok(()), "padded is fine");
        assert!(with("AAAA", "BTBZMqHH6r4Tts7J_aSIgg").is_err());
        assert!(with(PHONE, "").is_err());
        assert!(with("%%", "BTBZMqHH6r4Tts7J_aSIgg").is_err());
    }
}

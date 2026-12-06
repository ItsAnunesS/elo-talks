use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use anyhow::{anyhow, ensure, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::{rngs::SysRng, TryRng};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
}
pub fn random() -> Zeroizing<Vec<u8>> {
    let mut b = Zeroizing::new(vec![0; 32]);
    SysRng
        .try_fill_bytes(&mut b)
        .expect("Operating system randomness unavailable");
    b
}
fn derive(secret: &[u8], salt: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let p = Params::new(65536, 3, 1, Some(32)).map_err(|_| anyhow!("Invalid parameters"))?;
    let mut key = Zeroizing::new(vec![0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p)
        .hash_password_into(secret, salt, &mut key)
        .map_err(|_| anyhow!("Failed to derive key"))?;
    Ok(key)
}
pub fn wrap(master: &[u8], secret: &[u8], context: &str) -> Result<Envelope> {
    let salt = random();
    let mut nonce = [0; 12];
    SysRng
        .try_fill_bytes(&mut nonce)
        .map_err(|_| anyhow!("Operating system randomness unavailable"))?;
    let key = derive(secret, &salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow!("Invalid key"))?;
    let ciphertext = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: master,
                aad: context.as_bytes(),
            },
        )
        .map_err(|_| anyhow!("Failed to protect key"))?;
    Ok(Envelope {
        salt: hex::encode(&*salt),
        nonce: hex::encode(nonce),
        ciphertext: hex::encode(ciphertext),
    })
}
pub fn unwrap(e: &Envelope, secret: &[u8], context: &str) -> Result<Zeroizing<Vec<u8>>> {
    let salt = hex::decode(&e.salt)?;
    let nonce = hex::decode(&e.nonce)?;
    ensure!(
        salt.len() == 32 && nonce.len() == 12 && e.ciphertext.len() == 96,
        "Invalid vault"
    );
    let nonce = Nonce::try_from(nonce.as_slice()).map_err(|_| anyhow!("Invalid vault"))?;
    let key = derive(secret, &salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow!("Invalid key"))?;
    let plain = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &hex::decode(&e.ciphertext)?,
                aad: context.as_bytes(),
            },
        )
        .map_err(|_| anyhow!("Incorrect credential or modified vault"))?;
    ensure!(plain.len() == 32, "Invalid key");
    Ok(Zeroizing::new(plain))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opens_envelope_created_with_previous_crypto_dependencies() {
        // Generated with aes-gcm 0.10.3 and argon2 0.5.3 using the vault's KDF parameters.
        let envelope = Envelope {
            salt: "202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f".into(),
            nonce: "070707070707070707070707".into(),
            ciphertext: "4f1e7ddce0b426e021e2412a80c129f8955fb2f682ddedfdb906267f65be1c2e35658cf0fc095f8e96c6aab61fff39b4".into(),
        };
        let expected: Vec<u8> = (0..32).collect();
        assert_eq!(
            *unwrap(
                &envelope,
                b"legacy compatibility password",
                "vault:password"
            )
            .unwrap(),
            expected
        );
        assert!(unwrap(&envelope, b"wrong password", "vault:password").is_err());
        assert!(unwrap(&envelope, b"legacy compatibility password", "vault:pin").is_err());
    }
    #[test]
    fn authentication_and_domain_separation() {
        let m = random();
        let mut e = wrap(&m, b"long password", "vault:password").unwrap();
        assert_eq!(*unwrap(&e, b"long password", "vault:password").unwrap(), *m);
        assert!(unwrap(&e, b"wrong", "vault:password").is_err());
        assert!(unwrap(&e, b"long password", "vault:pin").is_err());
        let mut corrupted = hex::decode(&e.ciphertext).unwrap();
        corrupted[0] ^= 1;
        e.ciphertext = hex::encode(corrupted);
        assert!(unwrap(&e, b"long password", "vault:password").is_err());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod glib_regression {
    use gtk::glib::prelude::ToVariant;
    #[test]
    fn string_variant_iterators_use_valid_out_pointer() {
        let v = ["one", "two", "three"].to_variant();
        assert_eq!(
            v.array_iter_str().unwrap().collect::<Vec<_>>(),
            ["one", "two", "three"]
        );
        assert_eq!(
            v.array_iter_str().unwrap().rev().collect::<Vec<_>>(),
            ["three", "two", "one"]
        );
        assert_eq!(v.array_iter_str().unwrap().nth(1), Some("two"));
        assert_eq!(v.array_iter_str().unwrap().nth_back(1), Some("two"));
    }
}

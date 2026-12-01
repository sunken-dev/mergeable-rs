//! The GitHub App JWT, as Probot's `@octokit/auth-app` 6.0.4 makes it.
//!
//! auth-app calls `githubAppJwt({id: +appId, privateKey})` of `universal-github-app-jwt` 1.1.2
//! (`dist-node/index.js`), which signs `{iat, exp, iss}` with `jsonwebtoken` 9.0.2
//! (`sign.js`, `lib/validateAsymmetricKey.js`) under Node 20, all as installed in
//! `mergeable-js-sut:6f55264`. The key is parsed at every signing, so a key that cannot sign
//! fails each token request, not the start of the app.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use jiff::Timestamp;
use mergeable_core::js::json_number;
use rsa::pkcs1::RsaPrivateKeyRef;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::der::Decode as _;
use rsa::pkcs8::{ObjectIdentifier, PrivateKeyInfoRef};
use rsa::sha2::Sha256;
use rsa::signature::{SignatureEncoding as _, Signer as _};

/// `iat` is this many seconds before now, against clock skew.
const IAT_SAFETY_MARGIN: i64 = 30;
/// `exp` is this many seconds after `iat`.
const LIFETIME: i64 = 10 * 60;
const MIN_MODULUS_BITS: usize = 2048;

const NOT_ASYMMETRIC: &str = "secretOrPrivateKey must be an asymmetric key when using RS256";
const TOO_SMALL: &str = "secretOrPrivateKey has a minimum key size of 2048 bits for RS256";
const EC: &str = r#""alg" parameter for "ec" key type must be one of: ES256, ES384, ES512."#;
const RSA_PSS: &str =
    r#""alg" parameter for "rsa-pss" key type must be one of: PS256, PS384, PS512."#;

const OID_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const OID_RSA_PSS: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.10");
const OID_EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const OID_DSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10040.4.1");
const OID_X25519: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.110");
const OID_X448: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.111");
const OID_ED25519: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");
const OID_ED448: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.113");

/// Why the private key cannot sign the app JWT; the text is jsonwebtoken's.
#[derive(Debug)]
pub(crate) struct KeyError(String);

impl KeyError {
    fn new(message: &str) -> Self {
        Self(message.to_owned())
    }
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The RS256 app JWT `{"iat":now-30,"exp":now+570,"iss":<app id>}`, with `now` in whole
/// seconds and the app id written as `JSON.stringify` writes the number.
pub(crate) fn app_jwt(app_id: f64, pem: &str, now: Timestamp) -> Result<String, KeyError> {
    let key = private_key(pem)?;
    let iat = now.as_millisecond().div_euclid(1000) - IAT_SAFETY_MARGIN;
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(format!(
        r#"{{"iat":{iat},"exp":{},"iss":{}}}"#,
        iat + LIFETIME,
        json_number(app_id)
    ));
    let signed = format!("{header}.{payload}");
    let signature = SigningKey::<Sha256>::new(key)
        .try_sign(signed.as_bytes())
        .map_err(|error| KeyError(format!("RS256 signing failed: {error}")))?;
    Ok(format!(
        "{signed}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_vec())
    ))
}

/// The RSA key of the first PEM block Node's `createPrivateKey` would read, or jsonwebtoken's
/// error for it.
///
/// Like OpenSSL, the reader skips text around the blocks and blocks that hold no private key,
/// and ignores whitespace in a block's body. A key Node reads but jsonwebtoken refuses for RS256
/// gets jsonwebtoken's message; non-RSA keys are told apart by their PKCS#8 algorithm or PEM
/// label alone, without checking their key data.
fn private_key(pem: &str) -> Result<rsa::PrivateKey, KeyError> {
    for (label, body) in pem_blocks(pem) {
        let Ok(der) = STANDARD.decode(body) else {
            continue;
        };
        let read = match label {
            "RSA PRIVATE KEY" => rsa_key(&der),
            "PRIVATE KEY" => pkcs8_key(&der),
            "EC PRIVATE KEY" => Some(Err(KeyError::new(EC))),
            "DSA PRIVATE KEY" => Some(Err(unknown_key_type("dsa"))),
            _ => None,
        };
        if let Some(read) = read {
            return read;
        }
    }
    Err(KeyError::new(NOT_ASYMMETRIC))
}

/// A PKCS#1 `RSAPrivateKey`; `None` when it does not parse.
fn rsa_key(der: &[u8]) -> Option<Result<rsa::PrivateKey, KeyError>> {
    let parsed = RsaPrivateKeyRef::from_der(der).ok()?;
    let modulus = parsed.modulus.as_bytes();
    let modulus = &modulus[modulus.iter().take_while(|&&byte| byte == 0).count()..];
    let bits = modulus.first().map_or(0, |&first| {
        modulus.len() * 8 - first.leading_zeros() as usize
    });
    if bits < MIN_MODULUS_BITS {
        return Some(Err(KeyError::new(TOO_SMALL)));
    }
    rsa::PrivateKey::try_from(parsed).ok().map(Ok)
}

/// A PKCS#8 `PrivateKeyInfo`; `None` when it does not parse or holds an unknown algorithm.
fn pkcs8_key(der: &[u8]) -> Option<Result<rsa::PrivateKey, KeyError>> {
    let info = PrivateKeyInfoRef::try_from(der).ok()?;
    let inner = info.private_key.as_bytes();
    match info.algorithm.oid {
        OID_RSA => rsa_key(inner),
        OID_RSA_PSS => rsa_key(inner).map(|key| key.and(Err(KeyError::new(RSA_PSS)))),
        OID_EC => Some(Err(KeyError::new(EC))),
        OID_DSA => Some(Err(unknown_key_type("dsa"))),
        OID_X25519 => Some(Err(unknown_key_type("x25519"))),
        OID_X448 => Some(Err(unknown_key_type("x448"))),
        OID_ED25519 => Some(Err(unknown_key_type("ed25519"))),
        OID_ED448 => Some(Err(unknown_key_type("ed448"))),
        _ => None,
    }
}

fn unknown_key_type(key_type: &str) -> KeyError {
    KeyError(format!("Unknown key type \"{key_type}\"."))
}

/// The `(label, base64 body)` of each PEM block whose `BEGIN` and `END` lines start a line and
/// name the same label.
fn pem_blocks(pem: &str) -> impl Iterator<Item = (&str, String)> {
    let mut lines = pem.lines();
    std::iter::from_fn(move || {
        loop {
            let line = lines.next()?.trim_end();
            let Some(label) = line
                .strip_prefix("-----BEGIN ")
                .and_then(|rest| rest.strip_suffix("-----"))
            else {
                continue;
            };
            let end = format!("-----END {label}-----");
            let mut body = String::new();
            for line in lines.by_ref() {
                let line = line.trim_end();
                if line.starts_with("-----END ") {
                    if line == end {
                        return Some((label, body));
                    }
                    break;
                }
                body.extend(line.chars().filter(|c| !c.is_ascii_whitespace()));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use jiff::Timestamp;
    use rsa::pkcs1::{DecodeRsaPrivateKey as _, EncodeRsaPrivateKey as _};
    use rsa::pkcs1v15::{Signature, VerifyingKey};
    use rsa::pkcs8::der::Encode as _;
    use rsa::pkcs8::der::asn1::OctetStringRef;
    use rsa::pkcs8::spki::AlgorithmIdentifierRef;
    use rsa::pkcs8::{
        EncodePrivateKey as _, EncodePublicKey as _, LineEnding, ObjectIdentifier,
        PrivateKeyInfoRef,
    };
    use rsa::sha2::Sha256;
    use rsa::signature::Verifier as _;

    use super::app_jwt;

    const NOT_ASYMMETRIC: &str = "secretOrPrivateKey must be an asymmetric key when using RS256";

    fn pkcs1() -> &'static str {
        harness::keys::test_private_key_pem().unwrap()
    }

    fn key() -> rsa::PrivateKey {
        rsa::PrivateKey::from_pkcs1_pem(pkcs1()).unwrap()
    }

    fn now() -> Timestamp {
        Timestamp::from_second(1_700_000_000).unwrap()
    }

    fn pem(label: &str, der: &[u8]) -> String {
        let body = STANDARD.encode(der);
        let lines: Vec<&str> = body
            .as_bytes()
            .chunks(64)
            .map(|chunk| std::str::from_utf8(chunk).unwrap())
            .collect();
        format!(
            "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
            lines.join("\n")
        )
    }

    fn pkcs8_with(oid: &str, private_key: &[u8]) -> String {
        let info = PrivateKeyInfoRef::new(
            AlgorithmIdentifierRef {
                oid: ObjectIdentifier::new_unwrap(oid),
                parameters: None,
            },
            OctetStringRef::new(private_key).unwrap(),
        );
        pem("PRIVATE KEY", &info.to_der().unwrap())
    }

    fn small_key_pkcs1_der() -> Vec<u8> {
        let key = rsa::PrivateKey::new(&mut rand::rng(), 1024).unwrap();
        key.to_pkcs1_der().unwrap().as_bytes().to_vec()
    }

    /// The header and payload of `jwt` as JSON text, after checking its signature.
    fn decode(jwt: &str) -> (String, String) {
        let (signed, signature) = jwt.rsplit_once('.').unwrap();
        let signature =
            Signature::try_from(URL_SAFE_NO_PAD.decode(signature).unwrap().as_slice()).unwrap();
        VerifyingKey::<Sha256>::new(key().to_public_key())
            .verify(signed.as_bytes(), &signature)
            .unwrap();
        let (header, payload) = signed.split_once('.').unwrap();
        let text = |part: &str| String::from_utf8(URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap();
        (text(header), text(payload))
    }

    #[test]
    fn app_jwt_matches_universal_github_app_jwt() {
        // githubAppJwt({id: 42, privateKey, now: 1700000000}) in mergeable-js-sut:6f55264.
        let (header, payload) = decode(&app_jwt(42.0, pkcs1(), now()).unwrap());
        assert_eq!(header, r#"{"alg":"RS256","typ":"JWT"}"#);
        assert_eq!(payload, r#"{"iat":1699999970,"exp":1700000570,"iss":42}"#);
    }

    #[test]
    fn iat_counts_whole_seconds() {
        let now = Timestamp::from_millisecond(1_700_000_000_999).unwrap();
        let (_, payload) = decode(&app_jwt(42.0, pkcs1(), now).unwrap());
        assert_eq!(payload, r#"{"iat":1699999970,"exp":1700000570,"iss":42}"#);
    }

    #[test]
    fn iss_is_the_app_id_as_json_stringify_writes_it() {
        // The app id is Number(APP_ID), so APP_ID=0x2A and APP_ID=4.2e1 both give 42.
        for (app_id, iss) in [
            (42.0, "42"),
            (42.5, "42.5"),
            (-3.0, "-3"),
            (1e21, "1e+21"),
            (f64::INFINITY, "null"),
        ] {
            let (_, payload) = decode(&app_jwt(app_id, pkcs1(), now()).unwrap());
            assert_eq!(
                payload,
                format!(r#"{{"iat":1699999970,"exp":1700000570,"iss":{iss}}}"#),
                "{app_id}"
            );
        }
    }

    #[test]
    fn pkcs8_key_signs() {
        let pkcs8 = key().to_pkcs8_pem(LineEnding::LF).unwrap();
        decode(&app_jwt(42.0, &pkcs8, now()).unwrap());
    }

    #[test]
    fn pem_forms_node_reads_sign() {
        let public = key()
            .to_public_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        let one_line_body = {
            let body: String = pkcs1()
                .lines()
                .filter(|line| !line.starts_with("-----"))
                .collect();
            format!("-----BEGIN RSA PRIVATE KEY-----\n{body}\n-----END RSA PRIVATE KEY-----\n")
        };
        let forms = [
            ("text before", format!("hello world\n{}", pkcs1())),
            ("text after", format!("{}trailing junk\n", pkcs1())),
            ("CRLF", pkcs1().replace('\n', "\r\n")),
            ("public key first", format!("{public}{}", pkcs1())),
            (
                "indented body",
                pkcs1()
                    .replace('\n', "\n ")
                    .replace("\n -----END", "\n-----END"),
            ),
            ("one-line body", one_line_body),
            ("no final newline", pkcs1().trim_end().to_owned()),
        ];
        for (name, pem) in forms {
            let jwt = app_jwt(42.0, &pem, now());
            assert!(jwt.is_ok(), "{name}: {:?}", jwt.err());
        }
    }

    #[test]
    fn unusable_keys_fail_with_jsonwebtoken_messages() {
        let pkcs1_der = key().to_pkcs1_der().unwrap().as_bytes().to_vec();
        let small = small_key_pkcs1_der();
        let public = key()
            .to_public_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        let ec = r#""alg" parameter for "ec" key type must be one of: ES256, ES384, ES512."#;
        // Messages of jsonwebtoken 9.0.2 under Node 20 in mergeable-js-sut:6f55264.
        let cases = [
            (
                "garbage body",
                "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n".to_owned(),
                NOT_ASYMMETRIC,
            ),
            (
                "indented lines",
                pkcs1()
                    .lines()
                    .map(|line| format!("  {line}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                NOT_ASYMMETRIC,
            ),
            (
                "END label differs",
                pkcs1().replace("END RSA PRIVATE KEY", "END PRIVATE KEY"),
                NOT_ASYMMETRIC,
            ),
            ("public key only", public, NOT_ASYMMETRIC),
            (
                "encrypted",
                pem("ENCRYPTED PRIVATE KEY", &[0x30, 0x00]),
                NOT_ASYMMETRIC,
            ),
            (
                "1024 bits",
                pem("RSA PRIVATE KEY", &small),
                "secretOrPrivateKey has a minimum key size of 2048 bits for RS256",
            ),
            (
                "1024-bit rsa-pss",
                pkcs8_with("1.2.840.113549.1.1.10", &small),
                "secretOrPrivateKey has a minimum key size of 2048 bits for RS256",
            ),
            (
                "rsa-pss",
                pkcs8_with("1.2.840.113549.1.1.10", &pkcs1_der),
                r#""alg" parameter for "rsa-pss" key type must be one of: PS256, PS384, PS512."#,
            ),
            (
                "ec pkcs8",
                pkcs8_with("1.2.840.10045.2.1", &[0x30, 0x00]),
                ec,
            ),
            ("ec sec1", pem("EC PRIVATE KEY", &[0x30, 0x00]), ec),
            (
                "ed25519",
                pkcs8_with("1.3.101.112", &[0x04, 0x00]),
                r#"Unknown key type "ed25519"."#,
            ),
            (
                "ed448",
                pkcs8_with("1.3.101.113", &[0x04, 0x00]),
                r#"Unknown key type "ed448"."#,
            ),
            (
                "x25519",
                pkcs8_with("1.3.101.110", &[0x04, 0x00]),
                r#"Unknown key type "x25519"."#,
            ),
            (
                "dsa",
                pkcs8_with("1.2.840.10040.4.1", &[0x02, 0x01, 0x01]),
                r#"Unknown key type "dsa"."#,
            ),
        ];
        for (name, pem, message) in cases {
            let error = app_jwt(42.0, &pem, now()).unwrap_err();
            assert_eq!(error.to_string(), message, "{name}");
        }
    }
}

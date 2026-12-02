// The single reader of NOEXP_UPDATE_PUBLIC_KEY: trimmed contents of the Tauri .pub file.
const readPublicKey = env => env.NOEXP_UPDATE_PUBLIC_KEY?.trim() || undefined;

// For release steps that cannot run without the updater public key.
export function requireUpdatePublicKey(env) {
  const pubkey = readPublicKey(env);
  if (!pubkey) throw new Error("NOEXP_UPDATE_PUBLIC_KEY is not set. Set it to the full contents of the Tauri updater .pub file (see clients/UPDATES.md).");
  return pubkey;
}

// Tauri signs bundles when a release signer is present. Public-only builds can
// verify and install updates signed on a separate machine.
export function signingOverlay(env) {
  const pubkey = readPublicKey(env);
  const privateKey = env.TAURI_SIGNING_PRIVATE_KEY?.trim();
  if (env.NOEXP_CI_SIGNING === "1" && Boolean(pubkey) !== Boolean(privateKey)) {
    throw new Error("Configure the CI updater public and private keys together.");
  }
  if (privateKey && !pubkey) throw new Error("A signing private key requires a compiled updater public key.");
  if (privateKey && pubkey) {
    return { bundle: { createUpdaterArtifacts: true }, plugins: { updater: { pubkey } } };
  }
}

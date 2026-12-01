// Tauri signs bundles when a release signer is present. Public-only builds can
// verify and install updates signed on a separate machine.
export function signingOverlay(env) {
  const pubkey = env.NOEXP_UPDATE_PUBLIC_KEY?.trim();
  const privateKey = env.TAURI_SIGNING_PRIVATE_KEY?.trim();
  if (env.NOEXP_CI_SIGNING === "1" && Boolean(pubkey) !== Boolean(privateKey)) {
    throw new Error("Configure the CI updater public and private keys together.");
  }
  if (privateKey && !pubkey) throw new Error("A signing private key requires a compiled updater public key.");
  if (privateKey && pubkey) {
    return { bundle: { createUpdaterArtifacts: true }, plugins: { updater: { pubkey } } };
  }
}

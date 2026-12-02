// Environment switcher (local folder or SSH server), remote Files and remote Terminal.
export const envEn = {
  "env.title": "Environment",
  "env.loadFailed": "Couldn't load the environment",
  "env.retryLoad": "Retry",
  "env.local": "Local",
  "env.remote": "Remote servers",
  "env.connectServer": "Connect remote server",
  "env.destination": "Server: user@host[:port] or an ~/.ssh/config alias",
  "env.destinationSpaces": "A server address cannot contain spaces.",
  "env.destinationPort": "Write the port as host:port, from 1 to 65535.",
  "env.remoteDir": "Remote folder",
  "env.remoteDirPlaceholder": "Absolute path on the server (optional)",
  "env.setRemoteDir": "Set",
  "env.keysFromConfig":
    "Keys, IdentityFile and ProxyJump come from ~/.ssh/config. noexp never asks for or stores a password. A first connection or a changed host key asks you to confirm the fingerprint.",
  "env.connecting": "Connecting…",
  "env.connect": "Connect",
  "env.released":
    "Disconnected {host}: no conversation uses it now, so its commands and port forwards were stopped.",
  "env.releaseFailed": "The conversation is now local, but disconnecting the server failed: {error}",
  "env.failedHint": "Reconnecting gave up after 5 minutes. Retry when the server is reachable.",
  "env.stoppedHint": "You disconnected this server. Connect it again to use it.",
  "env.localPortSame": "Local port (same)",
  "env.deleteServerConfirm": "Remove this server?",
  "env.remoteFilesReadOnly": "Remote files are read-only here. Content read from the server is untrusted.",
  "env.remoteNotReady": "{host} is not connected. Retry it from the environment switcher.",
  "env.untrustedSource": "Untrusted remote content · {source}",
  "env.remoteTerminalHint":
    "Commands run on {host} in its remote folder. Risky commands always need your confirmation, in every permission mode.",
  "env.previewRefused": "Port {port} cannot be shown in the preview.",
} as const;

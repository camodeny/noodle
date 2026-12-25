// Local TLS for a headset on the same Wi-Fi. Never install a cert or change system trust.
import { execFileSync } from 'node:child_process';
import { X509Certificate } from 'node:crypto';
import fs from 'node:fs';
import { isIPv4 } from 'node:net';
import { networkInterfaces } from 'node:os';
import path from 'node:path';

export function lanAddress(interfaces = networkInterfaces()) {
  for (const [name, entries] of Object.entries(interfaces)) {
    if (/^(utun|tun|tailscale|docker|veth|br-|virbr|wg\d)/i.test(name)) continue;
    for (const { internal, address } of entries) {
      if (!internal && isIPv4(address) && /^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(address)) {
        return address;
      }
    }
  }
  throw new Error('No LAN address found. Connect to Wi-Fi or pass --host <local IPv4 address>.');
}

export function credentials(root, host) {
  if (!isIPv4(host) || host === '0.0.0.0') throw new Error('Use a specific local IPv4 address with --https.');
  // Keep the key outside dist/ and reuse it while the LAN address stays the same.
  const dir = path.join(root, 'target', 'noodle-tls', host);
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const key = path.join(dir, 'key.pem');
  const cert = path.join(dir, 'cert.pem');
  const existing = fs.existsSync(cert) && fs.existsSync(key) && new X509Certificate(fs.readFileSync(cert));
  if (!existing || Date.parse(existing.validTo) < Date.now() + 86400000 || !existing.checkIP(host)) {
    const config = path.join(dir, 'openssl.cnf');
    fs.writeFileSync(config, `[req]
prompt = no
distinguished_name = subject
x509_extensions = server
[subject]
CN = Noodle local development
[server]
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = IP:${host}
`);
    execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '30',
      '-sha256', '-config', config, '-keyout', key, '-out', cert], { stdio: 'pipe' });
    fs.chmodSync(key, 0o600);
  }
  return { key: fs.readFileSync(key), cert: fs.readFileSync(cert) };
}

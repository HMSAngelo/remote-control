// Promote only the Windows Setup channel; preserve legacy and Android entries.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const [previous, installer, version, tag, output] = process.argv.slice(2);
assert(previous && installer && output && /^\d+\.\d+\.\d+$/.test(version));
assert.equal(tag, 'raf-v' + version);
const name = path.basename(installer);
assert.equal(name, 'RoyalAirForce-v' + version + '-Setup-x64.exe');
const seed = (process.env.UPDATE_SIGNING_KEY || '').trim();
assert(/^[0-9a-f]{64}$/i.test(seed), 'Expected existing update signing key');
const priv = crypto.createPrivateKey({ key: Buffer.from('302e020100300506032b657004220420' + seed, 'hex'), format: 'der', type: 'pkcs8' });
const pub = crypto.createPublicKey(priv);
const pins = fs.readFileSync(new URL('../../apps/remote-control/src/update.rs', import.meta.url), 'utf8');
assert.equal(pub.export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex'),
    pins.match(/UPDATE_PUBLIC_KEY_HEX: &str = "([a-f0-9]{64})"/)?.[1], 'Unexpected signing key');

const manifest = JSON.parse(fs.readFileSync(previous));
function payload(domain, entry) {
    return Buffer.from([domain, entry.version.trim().replace(/^v+/, ''), entry.sha256.trim().toLowerCase(), ''].join('\n'));
}
function verifies(domain, entry) {
    return crypto.verify(null, payload(domain, entry), pub, Buffer.from(entry.sig, 'hex'));
}
assert(verifies('remote-control-update-v1', manifest), 'Expected a valid legacy Windows entry');
assert(manifest.android?.code > 0 && manifest.android.urls?.length > 0, 'Preserved Android entry required');
if (manifest.windows_setup) {
    assert(verifies('remote-control-windows-setup-v1', manifest.windows_setup), 'Invalid previous Setup entry');
    const old = manifest.windows_setup.version.split('.').map(Number);
    const next = version.split('.').map(Number);
    const first = next.findIndex((n, i) => n !== old[i]);
    assert(first >= 0 && next[first] > old[first], 'Release must advance the installer channel');
}
const setup = {
    kind: 'windows-setup',
    version,
    sha256: crypto.createHash('sha256').update(fs.readFileSync(installer)).digest('hex'),
    notes: 'Windows Setup update / Windows 安装包覆盖升级',
    urls: ['https://github.com/HMSAngelo/remote-control/releases/download/' + tag + '/' + name],
};
setup.sig = crypto.sign(null, payload('remote-control-windows-setup-v1', setup), priv).toString('hex');
assert(verifies('remote-control-windows-setup-v1', setup));
assert(!verifies('remote-control-update-v1', setup));
manifest.windows_setup = setup;
fs.writeFileSync(output, JSON.stringify(manifest, null, 2) + '\n');
console.log('Verified installer manifest:', version, setup.sha256);

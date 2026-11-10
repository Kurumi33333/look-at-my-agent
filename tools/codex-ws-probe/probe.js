const WebSocket = require('ws');
const { spawn } = require('child_process');
const { Duplex } = require('stream');
const cp = spawn('cmd.exe', ['/C', 'codex', 'app-server', 'proxy'], { stdio: ['pipe', 'pipe', 'pipe'] });
cp.stderr.on('data', d => console.log('PROXY-ERR', d.toString().slice(0, 300)));
const sock = Duplex.from({ readable: cp.stdout, writable: cp.stdin });
const ws = new WebSocket('ws://localhost/', { createConnection: () => sock });
let n = 0;
ws.on('open', () => {
  console.log('OPEN');
  ws.send(JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { clientInfo: { name: 'lama', version: '0.1' } } }));
  setTimeout(() => {
    ws.send(JSON.stringify({ jsonrpc: '2.0', method: 'initialized', params: {} }));
    ws.send(JSON.stringify({ jsonrpc: '2.0', id: 2, method: 'thread/loaded/list', params: {} }));
  }, 600);
});
ws.on('message', m => { n++; console.log('MSG', m.toString().slice(0, 1500)); });
ws.on('error', e => console.log('ERR', e.message));
ws.on('unexpected-response', (req, res) => console.log('HTTP', res.statusCode));
setTimeout(() => { console.log('DONE msgs=' + n); cp.kill(); process.exit(0); }, 5000);

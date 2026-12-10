"""测试基建：统一的等待原语、服务夹具与 HTTP 夹具服务器。

所有 E2E 套件共享本模块，消除各套件副本的启动样板与等待实现漂移
（历史上各套件的 until 超时从 5s 到 90s 不等，负载高时假失败）。
"""
import http.server
import json
import subprocess
import tempfile
import threading
import time
import urllib.parse
from contextlib import contextmanager
from pathlib import Path

from core import Client
from contract import ROOT, free_port, wait_ready

# 全局统一等待上限：覆盖服务端最坏关停序列（任务 worker 10s + 推送 worker 20s）
# 与高负载下的编译/上传慢路径
DEFAULT_WAIT = 45


def until(check, seconds=DEFAULT_WAIT, description=''):
    """轮询等待 check() 返回真值；返回该真值，超时抛 AssertionError。"""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.05)
    label = description or getattr(check, '__name__', 'condition')
    raise AssertionError(f'condition timed out after {seconds}s: {label}')


class FixtureServer:
    """可编程 HTTP 夹具：按路径注册处理器，自动线程化，记录命中供断言。

        server = FixtureServer()
        server.route('/feed', lambda method, path, body, headers:
            server.json_response(200, {'ok': True}))
        server.start()

    handler(method, path, body_bytes, headers_dict) -> (status, body_bytes, headers_dict)
    未注册路径返回 404。
    """

    def __init__(self):
        self.hits = []     # (method, path)
        self.routes = {}   # path -> handler
        self._server = None
        self.port = None

    def route(self, path, handler):
        self.routes[path] = handler

    def json_response(self, status, payload, extra_headers=None):
        headers = {'Content-Type': 'application/json'}
        if extra_headers:
            headers.update(extra_headers)
        return status, json.dumps(payload, ensure_ascii=False).encode(), headers

    def start(self):
        outer = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = 'HTTP/1.1'

            def log_message(self, *args):
                pass

            def _handle(self):
                parts = urllib.parse.urlsplit(self.path)
                length = int(self.headers.get('Content-Length') or 0)
                body = self.rfile.read(length) if length else b''
                outer.hits.append((self.command, parts.path))
                entry = outer.routes.get(parts.path)
                if entry is None:
                    self.send_response(404)
                    self.send_header('Content-Length', '0')
                    self.end_headers()
                    return
                status, resp, headers = entry(self.command, parts.path, body, dict(self.headers))
                self.send_response(status)
                for name, value in (headers or {}).items():
                    self.send_header(name, value)
                self.send_header('Content-Length', str(len(resp)))
                self.end_headers()
                if self.command != 'HEAD':
                    self.wfile.write(resp)

            do_GET = _handle
            do_POST = _handle
            do_PUT = _handle
            do_PATCH = _handle
            do_DELETE = _handle

        self._server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        self.port = self._server.server_address[1]
        threading.Thread(target=self._server.serve_forever, daemon=True).start()
        return self

    def stop(self):
        if self._server:
            self._server.shutdown()
            self._server.server_close()


@contextmanager
def muke_server(config_text='', data_dir=None, setup_admin=True):
    """启动一个 muke serve 实例：临时数据目录、随机端口、干净生命周期。

        with muke_server() as env:
            env['admin'].call('save-post', {'content': 'x'})

    env 属性：base / root / data / config / process / admin / guest / log。
    admin/guest 已完成 state 握手；setup_admin=True 时先建号。
    """
    root = Path(tempfile.mkdtemp(prefix='muke-test-'))
    data = root / 'data' if data_dir is None else Path(data_dir)
    config = root / 'config.toml'
    config.write_text(config_text)
    base = f'http://127.0.0.1:{free_port()}'
    log = (root / 'server.log').open('w')
    process = subprocess.Popen(
        [str(ROOT / 'target/debug/muke'), '--config', str(config), '--data-dir', str(data),
         'serve', '--listen', base.removeprefix('http://'), '--frontend', str(ROOT / 'frontend')],
        cwd=root, stdout=log, stderr=log)
    try:
        wait_ready(base, process)
        admin = Client(base)
        guest = Client(base)
        admin.state()
        guest.state()
        if setup_admin:
            assert admin.call('setup', {'username': 'tester', 'password': 'Password12345'})[0] == 200
            admin.state()
        env = type('Env', (), {})()
        env.base, env.root, env.data, env.config = base, root, data, config
        env.process, env.admin, env.guest, env.log = process, admin, guest, log
        yield env
    finally:
        process.terminate()
        try:
            process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
        log.close()


def done_job(env, task_id, seconds=DEFAULT_WAIT):
    """等待任务离开 queued/running，返回任务行。"""
    def check():
        jobs = env.admin.call('tasks')[1]['jobs']
        job = next((j for j in jobs if j['id'] == task_id), None)
        if job and job['state'] not in ('queued', 'running'):
            return job
        return None
    return until(check, seconds, f'job {task_id} settles')

#!/usr/bin/env python3
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time
from core import Client
from contract import ROOT, free_port, wait_ready

with tempfile.TemporaryDirectory(prefix='muke-post-detail-') as temporary:
    data=Path(temporary)/'data'
    base=f'http://127.0.0.1:{free_port()}'
    process=subprocess.Popen([str(ROOT/'target/debug/muke'),'--data-dir',str(data),'serve','--listen',base[7:],'--frontend',str(ROOT/'frontend')],stdout=subprocess.DEVNULL,cwd=temporary)
    try:
        wait_ready(base,process)
        admin=Client(base);admin.state()
        assert admin.call('setup',{'username':'tester','password':'Password12345'})[0]==200
        with sqlite3.connect(data/'blog.sqlite') as db:
            for index in range(40):
                db.execute("INSERT INTO posts(content,images,created_at,updated_at) VALUES(?,'[]','2026-11-29T12:00:00Z','2026-11-29T12:00:00Z')",(f'详情测试 {index} '+('保留原动态内容。'*12),))
        admin.state()
        assert admin.upload('save-post','images[]',ROOT/'tests/fixtures/rss/pixel.png',{'id':40,'content':'详情测试 39 图片动态','keep':'[]'})['ok']
        guest=Client(base);guest.state()
        status,result=guest.call('posts',id=1)
        assert status==200 and [p['id'] for p in result['posts']]==[1] and result['total']==1 and result['next_cursor'] is None,result
        assert guest.call('posts',id=999999)[1]['posts']==[]
        for invalid in ['bad','0','-1']:
            assert guest.call('posts',id=invalid)[0]==422
        subprocess.run(['node','tests/rust/post-detail-browser.cjs',base],cwd=ROOT,check=True)
        task=admin.call('export',{})[1]['task_id']
        for _ in range(300):
            job=next(job for job in admin.call('tasks')[1]['jobs'] if job['id']==task)
            if job['state'] not in ('queued','running'):break
            time.sleep(0.1)
        assert job['state']=='succeeded',job
        port=free_port()
        static=subprocess.Popen(['python3','-m','http.server',str(port),'--bind','127.0.0.1','--directory',str(Path(temporary)/'dist')],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(0.3)
            subprocess.run(['node','tests/rust/post-detail-browser.cjs',f'http://127.0.0.1:{port}','static'],cwd=ROOT,check=True)
        finally:
            static.terminate();static.wait(timeout=15)
    finally:
        process.terminate();process.wait(timeout=15)

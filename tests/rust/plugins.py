#!/usr/bin/env python3
import concurrent.futures
import hashlib
import http.server
import json
from pathlib import Path
import sqlite3
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.request
from urllib.parse import urlsplit
from core import Client
from contract import ROOT, free_port, wait_ready


def until(check, seconds=45):
    deadline=time.monotonic()+seconds
    while time.monotonic()<deadline:
        value=check()
        if value:return value
        time.sleep(.05)
    raise AssertionError('condition timed out')


def main():
    with tempfile.TemporaryDirectory(prefix='muke-plugins-') as temporary:
        root=Path(temporary);data=root/'data'
        picture=root/'picture.png'
        subprocess.run(['magick','-size','900x600','plasma:fractal',str(picture)],check=True)
        image=picture.read_bytes()
        lock=threading.Lock()
        state={'targets':[],'requests':[],'hosts':[],'slow':False,'active':0,'peak':0,'referers':[],'model_rounds':[]}
        class Proxy(http.server.BaseHTTPRequestHandler):
            protocol_version='HTTP/1.1'
            def log_message(self,*args):pass
            def do_POST(self):
                length=int(self.headers.get('Content-Length') or 0);self.rfile.read(length)
                if urlsplit(self.path).path=='/v1/messages':
                    # SSE：流式与非流式调用共用（data: 行包装）
                    rounds=state.get('model_rounds') or []
                    fallback='[{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}]'
                    events=json.loads(rounds.pop(0) if rounds else fallback)
                    body=b''.join(f'data: {json.dumps(event,ensure_ascii=False)}\n\n'.encode() for event in events)
                else:
                    body=b'{}'
                self.send_response(200);self.send_header('Content-Type','text/event-stream');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
            def do_CONNECT(self):
                if self.path.endswith(':443'):
                    self.send_error(502);return
                with lock:state['targets'].append(self.path)
                self.send_response(200);self.end_headers();self.close_connection=False
            def do_GET(self):
                with lock:
                    path=urlsplit(self.path).path or self.path
                    state['requests'].append(path);state['hosts'].append(self.headers.get('Host'));state['referers'].append((path,self.headers.get('Referer')));state['active']+=1;state['peak']=max(state['peak'],state['active'])
                try:
                    if state['slow']:time.sleep(3)
                    else:time.sleep(.1)
                    status=200;headers={}
                    if path in ['/picture','/weibo-picture','/weibo-final']:body=image
                    elif path=='/weibo-cross':
                        status=302;headers['Location']='http://1.1.1.1/weibo-final';body=b''
                    elif path=='/weibo-same':
                        status=302;headers['Location']='/weibo-picture';body=b''
                    elif path.startswith('/weibo-feed'):
                        body=b'''<feed xmlns="http://www.w3.org/2005/Atom"><title>Weibo</title>
<entry><link rel="alternate" href="https://weibo.com/status/123"/><author><name>Fixture author</name></author><summary><![CDATA[<p>Weibo &amp; fixture</p><img src="http://8.8.8.8/weibo-same"><img src="http://8.8.8.8/weibo-cross"><img src="http://127.0.0.1/private-image"><img src="http://8.8.8.8/broken-image"><img src="http://8.8.8.8/fifth-image">]]></summary><updated>2026-11-26T12:00:00Z</updated></entry>
<entry><link href="https://weibo.com/status/456"/><title>Second weibo</title></entry></feed>'''
                    elif path=='/redirect-image':
                        status=302;headers['Location']='http://127.0.0.1/private-image';body=b''
                    elif path=='/index.json':
                        body=json.dumps({'plugins':[{'id':'demo','name':'演示插件','description':'索引条目','repo':'https://github.com/mukelab/muke-plugins','path':'plugins/demo'}]},ensure_ascii=False).encode()
                    elif path=='/hostapi':
                        body=b'{"ok": true, "source": "hostapi"}'
                    elif path=='/private-image':raise AssertionError('SSRF reached fixture')
                    elif path.startswith('/broken'):status=500;body=b'failed'
                    else:
                        body=f'''<rss version="2.0"><channel><title>Fixture {path}</title>
<item><guid>{path}-new</guid><title>Current entry</title><description><![CDATA[<p>Summary &amp; text</p><img src="http://8.8.8.8/picture"><img src="http://127.0.0.1/private-image"><img src="http://8.8.8.8/redirect-image">]]></description></item>
<item><guid>{path}-old</guid><title>Old entry</title><pubDate>2000-01-01 08:00:00</pubDate></item>
</channel></rss>'''.encode()
                    self.send_response(status)
                    for key,value in headers.items():self.send_header(key,value)
                    self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
                except (BrokenPipeError,ConnectionResetError):pass
                finally:
                    with lock:state['active']-=1
        proxy=http.server.ThreadingHTTPServer(('127.0.0.1',0),Proxy)
        threading.Thread(target=proxy.serve_forever,daemon=True).start()
        config=root/'config.toml';config.write_text(f'http_proxy = "http://127.0.0.1:{proxy.server_port}"\n')
        base=f'http://127.0.0.1:{free_port()}'
        command=[str(ROOT/'target/debug/muke'),'--config',str(config),'--data-dir',str(data),'serve','--listen',base[7:],'--frontend',str(ROOT/'frontend')]
        log=(root/'server.log').open('w+')
        process=subprocess.Popen(command,stdout=log,stderr=log)
        try:
            wait_ready(base,process)
            admin=Client(base);guest=Client(base);admin.state();guest.state()
            assert admin.call('setup',{'username':'tester','password':'Password12345'})[0]==200
            admin.state()
            for action in ['plugins','tasks']:
                assert guest.call(action)[0]==401
            assert guest.call('cancel-task',{'id':1})[0]==401
            try:guest.http.open(base+'/api/tasks/events');raise AssertionError('SSE must require admin')
            except urllib.error.HTTPError as error:assert error.code==401
            for path in ['/plugins/rss/backend/mod.rs','/plugins/rss/manifest.json']:
                try:guest.http.open(base+path);raise AssertionError('backend plugin files must not be served')
                except urllib.error.HTTPError as error:assert error.code==404
            assert guest.http.open(base+'/plugins/rss/plugin.js').status==200
            plugin=admin.call('plugins')[1]['plugins'][0]
            fields={field['key']:field['value'] for field in plugin['fields']}
            assert fields['auto_delete']=='1' and fields['retention_days']=='30'
            assert admin.call('save-plugin',{'id':'rss','enabled':1,'values':{'retention_days':0}})[0]==422
            assert not admin.call('plugins')[1]['plugins'][0]['enabled']
            assert admin.call('save-plugin',{'id':'rss','enabled':1,'values':{'_use_proxy':'1'}})[0]==200
            def jobs():return admin.call('tasks')[1]['jobs']
            def job(id):return next(job for job in jobs() if job['id']==id)
            def done(id):return until(lambda:job(id) if job(id)['state'] not in ['queued','running'] else None)
            status,result=admin.call('plugin-admin',{'id':'rss','op':'add','url':'http://127.0.0.1/feed'})
            assert status==200,result
            fid=result['id'];task=result['task_id'];assert done(task)['state']=='succeeded',job(task)
            response=guest.call('plugin-data',id='rss');assert response[0]==200,response
            rows=response[1]['data'];assert rows['total']==1,rows
            post=rows['posts'][0];assert post['source_key']=='rss:'+fid+':'+hashlib.sha1(b'/feed-new').hexdigest()[:16]
            assert 'url' not in rows['feeds'][0] and 'last_error' not in rows['feeds'][0]
            assert guest.call('posts')[1]['total']==0
            assert len(post['images'])==1,post
            image_name=post['images'][0]['ref'][3:]
            original=data/'uploads'/image_name;thumb=data/'rss-thumbs'/(image_name+'.webp')
            assert 0<original.stat().st_size<100*1024
            assert 0<thumb.stat().st_size<50*1024
            assert guest.http.open(base+post['images'][0]['thumb']).read()==thumb.read_bytes()
            assert '8.8.8.8' in state['hosts']  # 代理只见校验过的公网主机（域名由代理解析）
            assert '/private-image' not in state['requests']
            task=admin.call('sync-plugin',{'id':'rss'})[1]['task_id']
            assert done(task)['result']['added']==0
            with sqlite3.connect(data/'blog.sqlite') as db:
                db.execute("UPDATE posts SET created_at='2000-01-01T00:00:00Z' WHERE id=?",(post['id'],))
                db.execute("INSERT INTO post_likes VALUES(?,?,'2000')",(post['id'],'test'))
                db.execute("INSERT INTO comments(kind,target_id,author,content,created_at) VALUES('post',?,'a','c','2000')",(post['id'],))
            task=admin.call('sync-plugin',{'id':'rss'})[1]['task_id'];assert done(task)['state']=='succeeded'
            assert not original.exists() and not thumb.exists()
            with sqlite3.connect(data/'blog.sqlite') as db:
                assert db.execute('SELECT COUNT(*) FROM post_likes').fetchone()[0]==0
                assert db.execute('SELECT COUNT(*) FROM comments').fetchone()[0]==0
            post=guest.call('plugin-data',id='rss')[1]['data']['posts'][0]
            image_name=post['images'][0]['ref'][3:]
            assert admin.call('delete-post',{'id':post['id']})[0]==200
            # 软删：图片保留、行存在 → 重同步按 source_key 去重 added=0；永久删除才清图
            assert (data/'uploads'/image_name).exists() and (data/'rss-thumbs'/(image_name+'.webp')).exists()
            task=admin.call('sync-plugin',{'id':'rss'})[1]['task_id'];assert done(task)['result']['added']==0
            assert admin.call('purge-content',{'kind':'post','id':post['id']})[0]==200
            assert not (data/'uploads'/image_name).exists() and not (data/'rss-thumbs'/(image_name+'.webp')).exists()
            # Persistent schedule and independent feed requests, with two compressor jobs active.
            with sqlite3.connect(data/'blog.sqlite') as db:
                for i in range(4):
                    url=f'http://127.0.0.1/feed-{i}';id=hashlib.sha1(url.encode()).hexdigest()[:12]
                    db.execute('INSERT INTO rss_feeds(id,url,created_at) VALUES(?,?,?)',(id,url,'2026'))
            state['slow']=True
            task=admin.call('sync-plugin',{'id':'rss'})[1]['task_id']
            assert admin.call('sync-plugin',{'id':'rss'})[1]['task_id']==task
            until(lambda:job(task)['state']=='running')
            until(lambda:state['active']>=3)
            assert admin.call('purge-plugin-posts',{'id':'rss'})[0]==409
            assert admin.call('remove-plugin',{'id':'rss','purge':1})[0]==409
            start=time.monotonic()
            with concurrent.futures.ThreadPoolExecutor(max_workers=4) as executor:
                responses=list(executor.map(lambda _:guest.call('posts')[0],range(40)))
            assert responses==[200]*40 and time.monotonic()-start<4
            start=time.monotonic();assert admin.call('cancel-task',{'id':task})[1]['cancelled']
            assert done(task)['state']=='cancelled';assert time.monotonic()-start<4
            assert not (data/'runtime'/f'job-{task}').exists()
            state['slow']=False
            task=admin.call('sync-plugin',{'id':'rss'})[1]['task_id'];assert done(task)['state']=='succeeded'
            assert guest.call('plugin-data',id='rss')[1]['data']['total']==4
            until(lambda:(data/'runtime'/'tasks.sqlite').exists())
            until(lambda:sqlite3.connect(data/'runtime'/'tasks.sqlite').execute('SELECT COUNT(*) FROM schedules').fetchone()[0]==1)
            with sqlite3.connect(data/'runtime'/'tasks.sqlite') as db:db.execute('UPDATE schedules SET next_run=0')
            latest=max(j['id'] for j in jobs())
            scheduled=until(lambda:next((j for j in jobs() if j['id']>latest),None),8)
            assert done(scheduled['id'])['state']=='succeeded'
            subprocess.run(['node',str(ROOT/'tests/rust/plugins-browser.cjs'),base],check=True)
            subprocess.run(['node',str(ROOT/'tests/rust/plugin-admin-browser.cjs'),base],check=True)
            first=guest.call('plugin-data',id='rss')[1]['data']['posts'][0]
            with sqlite3.connect(data/'blog.sqlite') as db:
                db.execute("CREATE TRIGGER fail_remove BEFORE DELETE ON posts BEGIN SELECT RAISE(ABORT,'fixture failure'); END")
            assert admin.call('plugin-admin',{'id':'rss','op':'remove','feed_id':first['meta']['feed'],'purge':1})[0]==500
            with sqlite3.connect(data/'blog.sqlite') as db:
                assert db.execute('SELECT COUNT(*) FROM rss_feeds WHERE id=?',(first['meta']['feed'],)).fetchone()[0]==1
                assert db.execute('SELECT COUNT(*) FROM posts WHERE id=?',(first['id'],)).fetchone()[0]==1
                db.execute('DROP TRIGGER fail_remove')
            # Shared avatar references survive individual deletions; purge cleans plugin-owned files.
            posts=guest.call('plugin-data',id='rss')[1]['data']['posts']
            avatar_name='f'*32+'.webp'
            avatar=data/'uploads'/avatar_name
            avatar_thumb=data/'rss-thumbs'/(avatar_name+'.webp')
            avatar.write_bytes((data/'uploads'/posts[0]['images'][0]['ref'][3:]).read_bytes())
            avatar_thumb.write_bytes((data/'rss-thumbs'/(posts[0]['images'][0]['ref'][3:]+'.webp')).read_bytes())
            with sqlite3.connect(data/'blog.sqlite') as db:
                for post in posts[:2]:
                    meta=post['meta'];meta['avatar']='up:'+avatar_name
                    db.execute('UPDATE posts SET meta=? WHERE id=?',(json.dumps(meta),post['id']))
            assert admin.call('delete-post',{'id':posts[0]['id']})[0]==200
            assert avatar.exists() and avatar_thumb.exists()
            assert admin.call('purge-content',{'kind':'post','id':posts[1]['id']})[0]==200
            # posts[0] 已软删但仍引用共享头像；其永久删除后引用清零、文件回收
            assert avatar.exists() and avatar_thumb.exists()
            assert admin.call('purge-content',{'kind':'post','id':posts[0]['id']})[0]==200
            assert not avatar.exists() and not avatar_thumb.exists()
            assert admin.call('save-plugin',{'id':'rss','enabled':0})[0]==200
            remaining=guest.call('posts')[1]['posts'];assert len(remaining)==2
            saved_url=remaining[0]['images'][0]['thumb']
            assert guest.http.open(base+saved_url).status==200
            assert guest.call('plugin-data',id='rss')[0]==404
            assert admin.call('save-plugin',{'id':'rss','enabled':1})[0]==200
            assert guest.call('purge-plugin-posts',{'id':'rss'})[0]==401
            status,purge=admin.call('purge-plugin-posts',{'id':'rss'})
            assert status==200 and purge['deleted']==2,purge
            assert not list((data/'uploads').iterdir())
            assert not list((data/'rss-thumbs').iterdir())
            with sqlite3.connect(data/'blog.sqlite') as db:
                assert db.execute('SELECT COUNT(*) FROM plugin_tombstones').fetchone()[0]==0
                assert db.execute('SELECT COUNT(*) FROM rss_feeds').fetchone()[0]==5
            task=admin.call('sync-plugin',{'id':'rss'})[1]['task_id'];assert done(task)['result']['added']==5
            assert admin.call('remove-plugin',{'id':'rss','purge':0})[0]==200
            assert guest.call('posts')[1]['total']==5
            assert admin.call('plugins')[1]['plugins'][0]['removed']
            assert admin.call('save-plugin',{'id':'rss','enabled':1})[0]==200
            assert admin.call('remove-plugin',{'id':'rss','purge':1})[0]==200
            assert guest.call('posts')[1]['total']==0
            assert not list((data/'uploads').iterdir())
            assert not list((data/'rss-thumbs').iterdir())
            # DMS establishes a baseline, writes events and snapshot atomically, and preserves it on errors.
            desktop=root/'desktop';(desktop/'plugins'/'music').mkdir(parents=True)
            manifest=desktop/'plugins'/'music'/'plugin.json'
            manifest.write_text(json.dumps({'id':'music','name':'音乐','version':'1'}))
            assert admin.call('save-plugin',{'id':'dms','enabled':1,'values':{}})[0]==422
            assert admin.call('save-plugin',{'id':'dms','enabled':1,'values':{'config_dir':'relative'}})[0]==422
            assert admin.call('save-plugin',{'id':'dms','enabled':1,'values':{'config_dir':str(desktop)}})[0]==200
            assert 'module' not in guest.call('state')[1]['plugins']['dms']
            task=admin.call('sync-plugin',{'id':'dms'})[1]['task_id'];assert done(task)['result']['added']==0
            def snapshot():
                with sqlite3.connect(data/'blog.sqlite') as db:return db.execute("SELECT value FROM settings WHERE key='plugin:dms:snapshot'").fetchone()[0]
            baseline=snapshot()
            manifest.write_text('{}')
            task=admin.call('sync-plugin',{'id':'dms'})[1]['task_id'];assert done(task)['state']=='failed'
            assert snapshot()==baseline
            manifest.write_text(json.dumps({'id':'music','name':'音乐','version':'2'}))
            with sqlite3.connect(data/'blog.sqlite') as db:
                db.execute("CREATE TRIGGER fail_dms BEFORE INSERT ON posts WHEN NEW.source='dms' BEGIN SELECT RAISE(ABORT,'fixture failure'); END")
            task=admin.call('sync-plugin',{'id':'dms'})[1]['task_id'];assert done(task)['state']=='failed'
            assert snapshot()==baseline
            assert guest.call('posts')[1]['total']==0
            with sqlite3.connect(data/'blog.sqlite') as db:db.execute('DROP TRIGGER fail_dms')
            task=admin.call('sync-plugin',{'id':'dms'})[1]['task_id'];assert done(task)['result']['added']==1
            post=guest.call('posts')[1]['posts'][0]
            assert post['source']=='dms' and '音乐（1 → 2）' in post['content']
            seed=json.dumps([str(desktop.resolve()),1,'updated',post['content']],ensure_ascii=True,separators=(',',':')).replace('/',r'\/')
            assert post['source_key']=='snapshot:'+hashlib.sha256(seed.encode()).hexdigest()
            assert json.loads(snapshot())['revision']==2
            task=admin.call('sync-plugin',{'id':'dms'})[1]['task_id'];assert done(task)['result']['added']==0
            assert admin.call('delete-post',{'id':post['id']})[0]==200
            task=admin.call('sync-plugin',{'id':'dms'})[1]['task_id'];assert done(task)['result']['added']==0
            # Weibo keeps source keys, raw originals, Referer and immediate config updates.
            assert admin.call('save-plugin',{'id':'weibo','enabled':1,'values':{}})[0]==422
            assert admin.call('save-plugin',{'id':'weibo','enabled':1,'values':{'feed_url':'http://127.0.0.1/weibo-feed','max_items':1,'_use_proxy':'1'}})[0]==200
            assert guest.http.open(base+'/plugins/weibo/plugin.js').status==200
            task=admin.call('sync-plugin',{'id':'weibo'})[1]['task_id'];assert done(task)['result']['added']==1,job(task)
            post=guest.call('posts')[1]['posts'][0]
            assert post['source_key']=='weibo:123' and post['content']=='Weibo & fixture'
            assert post['meta']['name']=='Fixture author' and post['meta']['hide_source']==0
            assert len(post['images'])==2,post
            for item in post['images']:assert (data/'uploads'/item['ref'][3:]).read_bytes()==image
            assert ('/weibo-same','https://weibo.com/') in state['referers']
            assert ('/weibo-picture','https://weibo.com/') in state['referers']
            assert ('/weibo-cross','https://weibo.com/') in state['referers']
            assert ('/weibo-final',None) in state['referers']
            assert '/fifth-image' not in state['requests'] and '/private-image' not in state['requests']
            before=state['requests'].count('/weibo-picture')
            task=admin.call('sync-plugin',{'id':'weibo'})[1]['task_id'];assert done(task)['result']['added']==0
            assert state['requests'].count('/weibo-picture')==before
            with sqlite3.connect(data/'blog.sqlite') as db:
                db.execute("CREATE TRIGGER fail_weibo_config BEFORE UPDATE ON posts WHEN OLD.source='weibo' BEGIN SELECT RAISE(ABORT,'fixture failure'); END")
            assert admin.call('save-plugin',{'id':'weibo','values':{'show_source':'0'}})[0]==500
            with sqlite3.connect(data/'blog.sqlite') as db:
                assert db.execute("SELECT value FROM settings WHERE key='plugin:weibo:show_source'").fetchone()[0]=='1'
                db.execute('DROP TRIGGER fail_weibo_config')
            assert admin.call('save-plugin',{'id':'weibo','values':{'show_source':'0'}})[0]==200
            assert guest.call('posts')[1]['posts'][0]['meta']['hide_source']==1
            task=admin.call('sync-plugin',{'id':'weibo','all':True})[1]['task_id'];assert done(task)['result']['added']==1
            assert guest.call('posts')[1]['total']==2
            subprocess.run(['node','tests/rust/weibo-browser.cjs',base],cwd=ROOT,check=True)
            assert admin.call('delete-post',{'id':post['id']})[0]==200
            # 软删：图片保留、行存在 → 全量重同步按 source_key 去重 added=0
            assert list((data/'uploads').iterdir())
            task=admin.call('sync-plugin',{'id':'weibo','all':True})[1]['task_id'];assert done(task)['result']['added']==0
            assert admin.call('purge-plugin-posts',{'id':'weibo'})[0]==200
            with sqlite3.connect(data/'blog.sqlite') as db:
                db.execute("CREATE TRIGGER fail_weibo BEFORE INSERT ON posts WHEN NEW.source='weibo' BEGIN SELECT RAISE(ABORT,'fixture failure'); END")
            task=admin.call('sync-plugin',{'id':'weibo'})[1]['task_id'];assert done(task)['state']=='failed'
            assert not list((data/'uploads').iterdir())
            with sqlite3.connect(data/'blog.sqlite') as db:
                assert db.execute('SELECT COUNT(*) FROM plugin_pending_media').fetchone()[0]==0
                db.execute('DROP TRIGGER fail_weibo')
            state['slow']=True
            task=admin.call('sync-plugin',{'id':'weibo'})[1]['task_id']
            until(lambda:job(task)['state']=='running')
            # 任务执行中保存配置立即成功，不与插件任务互斥
            assert admin.call('save-plugin',{'id':'weibo','values':{}})[0]==200
            assert admin.call('cancel-task',{'id':task})[0]==200
            assert done(task)['state']=='cancelled'
            assert not (data/'runtime'/f'job-{task}').exists()
            state['slow']=False
            task=admin.call('sync-plugin',{'id':'weibo'})[1]['task_id'];assert done(task)['result']['added']==1
            post=guest.call('posts')[1]['posts'][0]
            assert admin.call('remove-plugin',{'id':'weibo','purge':0})[0]==200
            assert guest.http.open(base+post['images'][0]['url']).read()==image
            # Simulate interruption after media copy; recovery preserves committed references.
            # 上限须覆盖服务端最坏关停序列（任务 worker 10s + 推送 worker 20s）
            process.terminate();process.wait(timeout=40)
            orphan_name='e'*32+'.png';orphan=data/'uploads'/orphan_name;orphan.write_bytes(image)
            with sqlite3.connect(data/'blog.sqlite') as db:
                db.execute('INSERT INTO plugin_pending_media VALUES(?)',('up:'+orphan_name,))
                db.execute('INSERT INTO plugin_pending_media VALUES(?)',(post['images'][0]['ref'],))
            process=subprocess.Popen(command,stdout=log,stderr=log);wait_ready(base,process)
            assert not orphan.exists()
            assert guest.http.open(base+post['images'][0]['url']).read()==image
            with sqlite3.connect(data/'blog.sqlite') as db:assert db.execute('SELECT COUNT(*) FROM plugin_pending_media').fetchone()[0]==0
            assert admin.call('remove-plugin',{'id':'weibo','purge':1})[0]==200
            assert not list((data/'uploads').iterdir())
            # Douban config validation and imported historical movie cards, without contacting Douban.
            assert admin.call('save-plugin',{'id':'douban','enabled':1,'values':{}})[0]==422
            assert admin.call('save-plugin',{'id':'douban','values':{'user_id':'../../private'}})[0]==422
            assert admin.call('save-plugin',{'id':'douban','values':{'category':'other'}})[0]==422
            assert admin.call('save-plugin',{'id':'douban','values':{'history_limit':501}})[0]==422
            assert admin.call('save-plugin',{'id':'douban','values':{'user_id':'tester123','category':'wish','history_limit':35,'_use_proxy':'1'}})[0]==200
            assert guest.http.open(base+'/plugins/douban/plugin.js').status==200
            for path in ['/plugins/douban/backend/mod.rs','/plugins/douban/manifest.json']:
                try:guest.http.open(base+path);raise AssertionError('backend plugin files must not be served')
                except urllib.error.HTTPError as error:assert error.code==404
            cover_name='d'*32+'.png';(data/'uploads'/cover_name).write_bytes(image)
            meta={'card':'movie','title':'电影 <script>fixture</script>','year':'2020','intro':'2020-01-01 / 中国 / 导演','rating':'★★★★☆','comment':'很好 & 好看','date':'2026-11-26','category':'想看'}
            with sqlite3.connect(data/'blog.sqlite') as db:
                db.execute("INSERT INTO posts(content,created_at,updated_at,images,meta,source,source_key,link) VALUES(?,?,?,?,?,'douban','douban:wish:123','https://movie.douban.com/subject/123/')",('想看电影','2026-11-26T21:00:00+08:00','2026-11-26T21:00:00+08:00',json.dumps(['up:'+cover_name]),json.dumps(meta)))
            subprocess.run(['node','tests/rust/douban-browser.cjs',base],cwd=ROOT,check=True)
            movie=guest.call('posts')[1]['posts'][0]
            assert movie['source_key']=='douban:wish:123' and movie['meta']==meta
            assert admin.call('remove-plugin',{'id':'douban','purge':0})[0]==200
            assert guest.http.open(base+movie['images'][0]['url']).read()==image
            assert admin.call('remove-plugin',{'id':'douban','purge':1})[0]==200
            # Sidecar 运行时（python 参考）：安装、宿主存储/http.fetch、事件订阅投递
            sidecar_repo=root/'sidecar-repo'
            shutil.copytree(ROOT/'examples/python-plugin',sidecar_repo)
            subprocess.run(['git','init','-q',str(sidecar_repo)],check=True)
            status,result=admin.call('install-plugin',{'source_kind':'local','source':str(sidecar_repo),'path':''})
            assert status==200,result
            assert done(result['task_id'])['state']=='succeeded'
            assert admin.call('save-plugin',{'id':'python-demo','enabled':1,'values':{'fetch_url':f'http://127.0.0.1:{proxy.server_port}/hostapi','_use_proxy':'1'}})[0]==200
            task=admin.call('sync-plugin',{'id':'python-demo'})[1]['task_id'];sync_job=done(task)
            assert sync_job['state']=='succeeded',sync_job
            with sqlite3.connect(data/'blog.sqlite') as db:
                rows=db.execute("SELECT source_key,content FROM posts WHERE source='python-demo' ORDER BY id").fetchall()
            fetch=next((key,content) for key,content in rows if key.startswith('fetch:'))
            assert 'HTTP 200' in fetch[1] and 'hostapi' in fetch[1],fetch
            with sqlite3.connect(data/'blog.sqlite') as db:
                stored=db.execute("SELECT value FROM plugin_storage WHERE plugin='python-demo' AND key='last_fetch'").fetchone()[0]
            assert 'hostapi' in stored and '"status":200' in stored,stored
            # 模型工具回调桥：python-demo 经 llm.generate+tools → 模型调 storage_stats → 终态
            state['model_rounds']=[
                "[{\"type\": \"message_start\", \"message\": {\"usage\": {\"input_tokens\": 8}}}, {\"type\": \"content_block_start\", \"index\": 0, \"content_block\": {\"type\": \"tool_use\", \"id\": \"t1\", \"name\": \"storage_stats\", \"input\": {}}}, {\"type\": \"content_block_delta\", \"index\": 0, \"delta\": {\"type\": \"input_json_delta\", \"partial_json\": \"{}\"}}, {\"type\": \"message_delta\", \"delta\": {\"stop_reason\": \"tool_use\"}, \"usage\": {\"output_tokens\": 3}}]",
                "[{\"type\": \"message_start\", \"message\": {\"usage\": {\"input_tokens\": 12}}}, {\"type\": \"content_block_delta\", \"index\": 0, \"delta\": {\"type\": \"text_delta\", \"text\": \"\u5b58\u50a8\u542b 2 \u4e2a\u952e\uff0c\u72b6\u6001\u6b63\u5e38\"}}, {\"type\": \"message_delta\", \"delta\": {\"stop_reason\": \"end_turn\"}, \"usage\": {\"output_tokens\": 6}}]",
            ]
            status,result=admin.call('save-llm-profile',{'name':'fixture','protocol':'anthropic','base_url':f'http://127.0.0.1:{proxy.server_port}/v1','model':'fx','max_tokens':1024,'api_key':'k'})
            assert status==200,result
            assert admin.call('save-plugin',{'id':'python-demo','values':{'ai_profile':result['id']}})[0]==200
            sync_job=done(admin.call('sync-plugin',{'id':'python-demo'})[1]['task_id'])
            assert sync_job['state']=='succeeded',sync_job
            with sqlite3.connect(data/'blog.sqlite') as db:
                analysis=db.execute("SELECT content FROM posts WHERE source='python-demo' AND source_key='ai-analysis'").fetchone()
                summary=db.execute("SELECT value FROM plugin_storage WHERE plugin='python-demo' AND key='ai_summary'").fetchone()[0]
            assert analysis and '存储含 2 个键' in analysis[0],analysis
            assert '"tools":1' in summary,summary
            # 文章摘要插件：摘要写回文章 summary（content.summary 宿主能力），不另发动态
            state['model_rounds']=["[{\"type\": \"message_start\", \"message\": {\"usage\": {\"input_tokens\": 9}}}, {\"type\": \"content_block_delta\", \"index\": 0, \"delta\": {\"type\": \"text_delta\", \"text\": \"AI 摘要：\"}}, {\"type\": \"content_block_delta\", \"index\": 0, \"delta\": {\"type\": \"text_delta\", \"text\": \"把组合能力交还给作者，是插件平台的第一性原理。\"}}, {\"type\": \"message_delta\", \"delta\": {\"stop_reason\": \"end_turn\"}, \"usage\": {\"output_tokens\": 4}}]"]
            digest_repo=root/'digest-repo'; shutil.copytree(ROOT/'examples/article-digest',digest_repo)
            subprocess.run(['git','init','-q',str(digest_repo)],check=True)
            status,result=admin.call('install-plugin',{'source_kind':'local','source':str(digest_repo),'path':''})
            assert status==200,result
            assert done(result['task_id'])['state']=='succeeded'
            assert admin.call('save-plugin',{'id':'article-digest','enabled':1,'values':{'site_url':base,'profile':1}})[0]==200
            long_body='插件平台的第一性原理是把组合能力交还给作者，让每个站点的形态由其作者决定。'*30
            status,result=admin.call('save-article',{'title':'平台随笔','content':long_body,'format':'md'})
            assert status==200,result
            until(lambda:sqlite3.connect(data/'blog.sqlite').execute("SELECT summary FROM articles WHERE title='平台随笔'").fetchone()[0]!='',60)
            with sqlite3.connect(data/'blog.sqlite') as db:
                row=db.execute("SELECT summary FROM articles WHERE title='平台随笔'").fetchone()
            assert '组合能力' in row[0],row
            articles=guest.call('articles')[1]
            teaser=next(a for a in articles['articles'] if a['title']=='平台随笔')
            assert '组合能力' in teaser['summary'],teaser
            assert not sqlite3.connect(data/'blog.sqlite').execute("SELECT 1 FROM posts WHERE source='article-digest'").fetchone()
            print('PASS: 文章摘要写回原文（content.summary + 时间线摘要展示，无额外动态）',flush=True)
            # 插件索引：覆盖 plugin_index_url 指向夹具，断言发现 action 返回条目
            assert admin.call('save-settings',{'plugin_index_url':f'http://127.0.0.1:{proxy.server_port}/index.json'})[0]==200
            status,index=admin.call('plugin-index')
            assert status==200 and index['plugins'][0]['id']=='demo',index
            assert guest.call('plugin-index')[0]==401
            print('PASS: 插件索引发现（可配置 URL、管理员专属）',flush=True)
            # SDK 全链路：muke-plugin 包（vendor 分发）的 sync/http.fetch/工具回调/events
            state['model_rounds']=["[{\"type\": \"message_start\", \"message\": {\"usage\": {\"input_tokens\": 9}}}, {\"type\": \"content_block_delta\", \"index\": 0, \"delta\": {\"type\": \"text_delta\", \"text\": \"SDK 工具链\"}}, {\"type\": \"content_block_delta\", \"index\": 0, \"delta\": {\"type\": \"text_delta\", \"text\": \"已就绪：键位齐全\"}}, {\"type\": \"message_delta\", \"delta\": {\"stop_reason\": \"end_turn\"}, \"usage\": {\"output_tokens\": 4}}]"]
            sdk_repo=root/'sdk-repo'; shutil.copytree(ROOT/'examples/sdk-demo',sdk_repo)
            subprocess.run(['git','init','-q',str(sdk_repo)],check=True)
            status,result=admin.call('install-plugin',{'source_kind':'local','source':str(sdk_repo),'path':''})
            assert status==200,result
            assert done(result['task_id'])['state']=='succeeded'
            assert admin.call('save-plugin',{'id':'sdk-demo','enabled':1,'values':{'fetch_url':f'http://127.0.0.1:{proxy.server_port}/hostapi','ai_profile':1}})[0]==200
            sync_job=done(admin.call('sync-plugin',{'id':'sdk-demo'})[1]['task_id'])
            assert sync_job['state']=='succeeded',sync_job
            with sqlite3.connect(data/'blog.sqlite') as db:
                keys=db.execute("SELECT source_key FROM posts WHERE source='sdk-demo' ORDER BY id").fetchall()
                fetch_ok=db.execute("SELECT value FROM plugin_storage WHERE plugin='sdk-demo' AND key='last_fetch'").fetchone()
            assert any(k[0].startswith('fetch:') for k in keys),keys
            assert any(k[0]=='ai-summary' for k in keys),keys
            assert 'hostapi' in (fetch_ok or ['',''])[0],fetch_ok
            data_result=guest.call('plugin-data',id='sdk-demo')
            assert data_result[0]==200 and any(i['title']=='last_fetch' for i in data_result[1]['data']['items'])
            print('PASS: SDK 全链路（serve/host_call/工具回调/events/data 端点）',flush=True)
            # 狗粮：评论哨兵——事件快照 + 流式模型评估 + storage 结论 + data 端点
            state['model_rounds']=[
                json.dumps([
                    {"type":"message_start","message":{"usage":{"input_tokens":9}}},
                    {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"{\"verdict\":\"spam\",\"reason\":\"广告推广\"}"}},
                    {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":4}},
                ],ensure_ascii=False),
            ]
            sentinel_repo=root/'sentinel-repo'; shutil.copytree(ROOT/'examples/comment-sentinel',sentinel_repo)
            subprocess.run(['git','init','-q',str(sentinel_repo)],check=True)
            status,result=admin.call('install-plugin',{'source_kind':'local','source':str(sentinel_repo),'path':''})
            assert status==200,result
            assert done(result['task_id'])['state']=='succeeded'
            assert admin.call('save-plugin',{'id':'comment-sentinel','enabled':1,'values':{'profile':1}})[0]==200
            target_id=admin.call('posts')[1]['posts'][0]['id']
            status,result=admin.call('comment',{'kind':'post','target':target_id,'author':'狗粮','content':'加微信低价引流广告'})
            assert status in (200,201,429),result
            if status in (200,201):
                until(lambda:sqlite3.connect(data/'blog.sqlite').execute("SELECT 1 FROM plugin_storage WHERE plugin='comment-sentinel' AND key LIKE 'comment:%'").fetchone() is not None,45)
                with sqlite3.connect(data/'blog.sqlite') as db:
                    verdict=db.execute("SELECT value FROM plugin_storage WHERE plugin='comment-sentinel' AND key LIKE 'comment:%'").fetchone()[0]
                assert '垃圾' in verdict and '广告' in verdict,verdict
                data_result=guest.call('plugin-data',id='comment-sentinel')
                assert data_result[0]==200 and any('垃圾' in (item.get('title') or '') for item in data_result[1]['data']['items']),data_result
            # Node.js 参考插件：安装 + sync 冒烟
            node_repo=root/'node-repo'; shutil.copytree(ROOT/'examples/node-plugin',node_repo)
            subprocess.run(['git','init','-q',str(node_repo)],check=True)
            status,result=admin.call('install-plugin',{'source_kind':'local','source':str(node_repo),'path':''})
            assert status==200,result
            assert done(result['task_id'])['state']=='succeeded'
            assert admin.call('save-plugin',{'id':'node-demo','enabled':1,'values':{'fetch_url':f'http://127.0.0.1:{proxy.server_port}/hostapi'}})[0]==200
            sync_job=done(admin.call('sync-plugin',{'id':'node-demo'})[1]['task_id'])
            assert sync_job['state']=='succeeded',sync_job
            with sqlite3.connect(data/'blog.sqlite') as db:
                assert db.execute("SELECT 1 FROM posts WHERE source='node-demo' AND source_key LIKE 'fetch:%'").fetchone()
            status,result=admin.call('save-post',{'content':'sidecar event trigger'})
            assert status==200,result
            trigger=result.get('id') or next(post['id'] for post in admin.call('posts')[1]['posts'] if post['content']=='sidecar event trigger')
            until(lambda:sqlite3.connect(data/'blog.sqlite').execute("SELECT 1 FROM plugin_storage WHERE plugin='python-demo' AND key='events_seen'").fetchone() is not None,30)
            with sqlite3.connect(data/'blog.sqlite') as db:
                seen=db.execute("SELECT value FROM plugin_storage WHERE plugin='python-demo' AND key='events_seen'").fetchone()[0]
            assert json.loads(seen)['count']>=1,seen
            if trigger:admin.call("delete-post",{"id":trigger})

            assert not (data/'uploads'/cover_name).exists()
            # SSE snapshots reflect durable jobs and stop on logout (no stale admin stream).
            stream=admin.http.open(base+'/api/tasks/events',timeout=5)
            event=stream.readline();assert event==b'event: tasks\n',event
            payload=stream.readline();assert b'"jobs"' in payload
            assert admin.call('logout',{})[0]==200
            until(lambda:stream.readline()==b'',3)
            stream.close()
            print('PASS: plugin registry, RSS/Atom task pipeline, proxied host validation, SSRF redirect isolation, image limits, expiry media cleanup, tombstones, concurrent fetching, API responsiveness, cancellation, persistent schedules, DMS baseline/rollback, Weibo sync/config rollback/media recovery, Douban cards/config and authenticated SSE')
        except BaseException:
            log.flush();log.seek(0);print(log.read());raise
        finally:
            process.terminate();process.wait(timeout=15);proxy.shutdown();log.close()

if __name__=='__main__':main()

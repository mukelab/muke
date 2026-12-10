#!/usr/bin/env python3
import concurrent.futures
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import urllib.request
import urllib.error
from core import Client
from contract import ROOT, free_port, wait_ready

with tempfile.TemporaryDirectory(prefix='muke-mobile-') as temporary:
    root=Path(temporary);data=root/'data';base=f'http://127.0.0.1:{free_port()}'
    process=subprocess.Popen([str(ROOT/'target/debug/muke'),'--data-dir',str(data),'serve','--listen',base[7:],'--frontend',str(ROOT/'frontend')],cwd=root,stdout=subprocess.DEVNULL)
    try:
        wait_ready(base,process)
        web=Client(base);web.state();assert web.call('setup',{'username':'tester','password':'Password12345'})[0]==200;web.state()
        def call(path,body=None,token=None,method=None):
            headers={}
            if body is not None:headers['Content-Type']='application/json'
            if token:headers['Authorization']='Bearer '+token
            request=urllib.request.Request(base+'/api/v1'+path,data=json.dumps(body).encode() if body is not None else None,headers=headers,method=method)
            opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
            try:
                with opener.open(request,timeout=15) as response:return response.status,json.load(response)
            except urllib.error.HTTPError as error:return error.code,json.load(error)
        assert call('/openapi.json')[1]['openapi']=='3.1.0'
        status,denied=call('/devices');assert status==401 and denied['error']['code']=='unauthorized',denied
        assert call('/posts',{'content':'unauthenticated'})[0] in (401,403)
        status,tokens=call('/auth/login',{'username':'tester','password':'Password12345','device_name':'Android fixture'})
        assert status==200,tokens
        access=tokens['access_token'];refresh=tokens['refresh_token']
        assert call('/state',token=access)[1]['admin']
        assert call('/devices',token=access)[1]['devices'][0]['name']=='Android fixture'
        assert call('/posts',{'content':'Native post'},access)[0]==200
        post=call('/posts',token=access)[1]['posts'][0]
        assert call('/posts/'+str(post['id']),token=access)[1]['posts'][0]['content']=='Native post'
        assert call('/posts/'+str(post['id']),{'pinned':1},access,'PATCH')[0]==200
        assert call('/posts',token=access)[1]['posts'][0]['pinned']==1
        assert call('/posts/'+str(post['id']),{'pinned':0},access,'PATCH')[0]==200
        assert call('/comments',{'kind':'post','target':post['id'],'author':'Mobile','content':'Native comment'},access)[0]==201
        visitor='a'*32
        assert call('/likes?token='+visitor,token=access)[1]['liked']==[]
        like=call('/posts/'+str(post['id'])+'/likes',{'token':visitor,'liked':True},access,'PUT')[1]
        assert like['liked'] and like['count']==1,like
        assert call('/likes?token='+visitor,token=access)[1]['liked']==[post['id']]
        unlike=call('/posts/'+str(post['id'])+'/likes',{'token':visitor,'liked':False},access,'PUT')[1]
        assert call('/posts/'+str(post['id'])+'/likes',{'token':visitor,'liked':False},access,'PUT')[1]['liked']==False  # 幂等
        assert not unlike['liked'] and unlike['count']==0,unlike
        assert call('/likes?token='+visitor,token=access)[1]['liked']==[]
        comments=call('/comments?kind=post&target='+str(post['id']),token=access)[1]['comments']
        # Disable the rate limit for two immediate fixture comments.
        assert call('/settings',{'comment_rate_seconds':0},access,'PATCH')[0]==200
        assert call('/comments',{'kind':'post','target':post['id'],'author':'Mobile','content':'Native reply','reply_to':comments[0]['id']},access)[0]==201
        replies=call('/comments?kind=post&target='+str(post['id']),token=access)[1]['comments']
        assert replies[-1]['reply_to']==comments[0]['id'] and replies[-1]['reply_name']=='Mobile',replies
        events=call('/events?after=0',token=access)[1]
        assert {e['resource'] for e in events['events']}=={'posts','comments'},events
        assert call('/events?after='+str(events['next_cursor']),token=access)[1]['events']==[]
        assert call('/events?after=-1',token=access)[0]==422
        history=call('/events?before=0',token=access)[1]
        assert [e['id'] for e in history['events']]==sorted([e['id'] for e in history['events']],reverse=True)
        assert call('/events?before=-1',token=access)[0]==422
        assert call('/devices/'+tokens['device_id']+'/push',token=access)[1]['subscription'] is None
        assert call('/devices/'+tokens['device_id']+'/push',{'endpoint':'http://invalid','p256dh':'bad','auth':'bad'},access)[0]==422
        assert call('/devices/'+tokens['device_id']+'/push/test',{},access)[0]==422
        assert call('/deployment/settings',{'site':'my-site-123','token':'secret-token'},access,'PATCH')[0]==200
        assert call('/deployment/settings',{'site':'my-site-456','token':''},access,'PATCH')[0]==200
        with sqlite3.connect(data/'blog.sqlite') as db:
            assert db.execute("SELECT value FROM settings WHERE key='netlify_token'").fetchone()[0]=='secret-token'
        assert call('/deployment/settings',{'site':'','token':''},access,'PATCH')[0]==200
        assert call('/deployment',None,access,'DELETE')[0]==409  # 无进行中部署
        assert call('/posts/'+str(post['id']),{'id':post['id']+1},access,'DELETE')[0]==200
        assert call('/posts',token=access)[1]['total']==0
        assert call('/comments/sync',{})[0] in (401,403)
        assert call('/comments/sync',{},access)[0]==422
        assert not call('/state',token=access)[1]['capabilities']['comment_sync']
        assert call('/settings',{'comment_provider':'giscus','giscus_repo':'owner/repo','giscus_repo_id':'R_test','giscus_category_id':'DIC_test'},access,'PATCH')[0]==200
        assert call('/state',token=access)[1]['capabilities']['comment_sync']
        status,sync=call('/comments/sync',{},access);assert status==201 and sync['task_id']>0,sync
        subprocess.run(['node',str(ROOT/'tests/rust/comment-sync-browser.cjs'),base],cwd=ROOT,check=True)
        with sqlite3.connect(data/'runtime'/'tasks.sqlite') as db:
            jobs=db.execute("SELECT state,result FROM jobs WHERE kind='comment_sync'").fetchall()
            assert jobs and all(state=='succeeded' and json.loads(result)['synced']==0 for state,result in jobs),jobs
            assert db.execute("SELECT count(*) FROM jobs WHERE kind='deploy'").fetchone()[0]==0
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            results=list(pool.map(lambda _:call('/auth/refresh',{'refresh_token':refresh}),range(2)))
        assert sorted(r[0] for r in results)==[200,401],results
        updated=next(r[1] for r in results if r[0]==200);access=updated['access_token']
        assert call('/devices',token=tokens['access_token'])[0]==401
        assert call('/devices/'+tokens['device_id'],{},access,'DELETE')[0]==200
        assert call('/devices',token=access)[0]==401
        assert call('/auth/refresh',{'refresh_token':updated['refresh_token']})[0]==401
        _,tokens=call('/auth/login',{'username':'tester','password':'Password12345','device_name':'Revocation fixture'})
        assert web.call('change-password',{'current':'Password12345','next':'Password56789'})[0]==200
        assert call('/devices',token=tokens['access_token'])[0]==401
        with sqlite3.connect(data/'blog.sqlite') as db:
            assert not db.execute('SELECT * FROM devices').fetchall()
            # 内容删除为软删（触发 update 事件）；devices 不在内容事件资源内
            assert db.execute("SELECT count(*) FROM events WHERE operation='update'").fetchone()[0]>0
        print('PASS: v1 contract, shared CRUD, device auth, rotating refresh races, revocation, password change, transactional events and replay')
    finally:
        process.terminate();process.wait(timeout=15)

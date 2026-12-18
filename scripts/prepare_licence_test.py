"""Prépare un serveur de licences local pour le test de bout en bout du module licence.
Crée : entreprise (avec logo), programme SCHEMALIO, licence 1 place, deux comptes actifs.
Écrit les variables KORXIA_TEST_* (export shell) sur la sortie standard."""
import json,os,secrets,shlex,struct,sys,urllib.request,urllib.error,zlib
BASE=sys.argv[1];TOKEN=os.environ['KORXIA_INTERNAL_TOKEN'];A={'Authorization':'Bearer '+TOKEN}
def call(m,p,body=None,h=None,raw=None,ct='application/json'):
    d=raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    r=urllib.request.Request(BASE+p,data=d,method=m,headers={**({'Content-Type':ct} if d is not None else {}),**(h or {})})
    try:
        with urllib.request.urlopen(r) as x:return json.loads(x.read() or b'null')
    except urllib.error.HTTPError as e:sys.exit(f'{m} {p} -> {e.code} {e.read()[:300]}')
def png():
    raw=b''.join(b'\x00'+b'\x0b\x2c\x44'*4 for _ in range(4))
    ch=lambda t,d:struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n'+ch(b'IHDR',struct.pack('>IIBBBBB',4,4,8,2,0,0,0))+ch(b'IDAT',zlib.compress(raw))+ch(b'IEND',b'')
org=call('POST','/admin/api/organizations',{'name':'Électricité Durand SARL','address':'12 rue des Lilas, 83170 Brignoles','email':'contact@durand.example'},A)
call('PUT',f"/admin/api/organizations/{org['id']}/logo",h=A,raw=png(),ct='image/png')
prod=call('POST','/admin/api/products',{'slug':'SCHEMALIO','name':'SCHÉMALIO'},A)
lic=call('POST','/admin/api/licenses',{'org_id':org['id'],'product_id':prod['id'],'max_users':3,'max_sessions':1,'offline_days':5},A)
pw='Essai-'+secrets.token_hex(4)
emails=[]
for i,role in enumerate(['master','user']):
    u=call('POST',f"/admin/api/organizations/{org['id']}/users",{'email':f'compte{i+1}@durand.example','display_name':f'Compte {i+1}','role':role,'products':[prod['id']]},A)
    call('POST','/api/v1/account/set-password',{'token':u['invitation_token'],'email':u['email'],'password':pw});emails.append(u['email'])
pem=call('GET','/api/v1/public-key')['pem']
for k,v in {'URL':BASE,'PEM':pem,'PRODUCT':'SCHEMALIO','KEY':lic['activation_code'],'EMAIL':emails[0],'EMAIL2':emails[1],'PASSWORD':pw}.items():
    print(f"export KORXIA_TEST_{k}={shlex.quote(v)}")

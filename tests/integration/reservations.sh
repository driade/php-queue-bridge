python3 - "$key" "${DEMO_REDIS_PORT:-16389}" "$tmp/job.json" <<'PY'
import json, re, subprocess, sys, time
from pathlib import Path
key, port, fixture = sys.argv[1:]
source = Path('src/driver.rs').read_text()
reserve = re.search(r'const RESERVE: &str = r#"(.*?)"#;', source, re.S)[1]
settle = re.search(r'const SETTLE: &str = r#"(.*?)"#;', source, re.S)[1]
def cli(*args):
    return subprocess.check_output(['redis-cli', '--raw', '-p', port, *map(str,args)]).decode().rstrip('\n')
def take(token):
    result=cli('EVAL', reserve, 5, key,key+':notify',key+':delayed',key+':reserved',key+':rust-rejected',int(time.time()),int(time.time())+60,token)
    status, _, raw=result.partition('\n')
    return int(status),raw
raw=Path(fixture).read_text().strip()
first=take('owner-A')[1]
cli('RPUSH',key,raw)
assert take('blocked')[0] == 2
cli('ZADD',key+':reserved',0,first)
second=take('owner-B')[1]
assert first != second
assert cli('EVAL',settle,2,key+':reserved',key+':delayed',first,int(time.time()),'delete',0) == '0'
assert cli('ZSCORE',key+':reserved',second)
assert cli('EVAL',settle,2,key+':reserved',key+':delayed',second,int(time.time()),'release',int(time.time())+100) == '1'
third=take('owner-C')[1]
assert third and third != second
assert cli('EVAL',settle,2,key+':reserved',key+':delayed',third,int(time.time()),'release',int(time.time())+100) == '1'
assert cli('ZCARD',key+':delayed') == '2'
print('Expired owner lost its reservation; both duplicate deliveries retained independently')
PY

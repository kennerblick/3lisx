#!/bin/bash
# Runs scripts with a real php-fpm and tries to run other files. Needs curl and the free port
# 18080, but no rights.
# Usage: packaging/test/php.sh <3lisx> <php-fpm>
server=$(realpath "$1")
php=$(realpath "$2")
cd "$(dirname "$0")"
. ./common.sh

work=$(mktemp -d)
trap 'result=$?
    [ $result = 0 ] || tail -n 30 "$work"/*.log
    kill $(jobs -p) 2>/dev/null || true
    wait
    rm -r "$work"
    exit $result' EXIT
cd "$work"

mkdir -p www/app
cat > www/app/index.php <<'PHP'
<?php echo $_SERVER["SCRIPT_FILENAME"], " ", $_SERVER["REMOTE_ADDR"], " ", $_GET["q"] ?? "";
PHP
cat > www/app/form.php <<'PHP'
<?php echo $_POST["name"] ?? strlen(file_get_contents("php://input"));
PHP
echo '<?php echo str_repeat("0123456789", 2000000);' > www/app/large.php
echo '<?php error_log("a message for the log"); header("Location: /x"); setcookie("a", "b");' \
    > www/app/redirect.php
echo '<?php sleep(30);' > www/app/slow.php
# PHP allows this ending by default if it has to guess.
echo '<?php echo "picture was run";' > www/app/picture.jpg

# The worst setting of cgi.fix_pathinfo, which is also the default.
cat > fpm.conf <<CONFIG
[global]
error_log = $work/fpm.log
daemonize = no
[www]
listen = $work/php.sock
pm = static
pm.max_children = 2
request_terminate_timeout = 2s
security.limit_extensions =
php_admin_value[cgi.fix_pathinfo] = 1
php_admin_value[log_errors] = 1
CONFIG
"$php" -n --fpm-config fpm.conf > php.log 2>&1 &
fpm=$!

cat > config.toml <<CONFIG
version = 1

[[listener]]
name = "http"
address = "127.0.0.1:18080"
protocol = "http"

[[upstream]]
name = "php"
servers = ["fastcgi://$work/php.sock"]

[[site]]
hosts = ["test.example"]
listeners = ["http"]

[[site.route]]
path = "/"
root = "$work/www"
index = ["index.html", "index.php"]

[[site.route]]
path = "/"
ending = ".php"
upstream = "php"
script_root = "$work/www"
CONFIG
"$server" run config.toml > server.log 2>&1 &

ask() {
    curl --silent --max-time 20 --path-as-is --header "Host: test.example" "$@"
}
url=http://127.0.0.1:18080
works() { answers /app/ 200 18080; }
eventually works

expect "start page" "$work/www/app/index.php 127.0.0.1 1 2" "$(ask "$url/app/?q=1%202")"
expect "form" Kim "$(ask --data name=Kim "$url/app/form.php")"
head -c 5000000 /dev/zero > upload
expect "upload" 5000000 \
    "$(ask --header "Content-Type: application/x-test" --data-binary @upload "$url/app/form.php")"
expect "large answer" 20000000 "$(ask "$url/app/large.php" | wc -c)"

answer=$(ask --include "$url/app/redirect.php" | tr -d '\r')
expect "status" "HTTP/1.1 302 Found" "$(head -n 1 <<< "$answer")"
expect "cookie" "set-cookie: a=b" "$(grep -i '^set-cookie' <<< "$answer")"
expect "nothing internal for visitors" 0 "$(grep -c 'message for the log' <<< "$answer" || true)"
logged() { grep '"event":"script message"' server.log | grep -q 'message for the log'; }
eventually logged
echo "ok: message in the log"

expect "picture" 200 "$(status /app/picture.jpg 18080)"
for path in /app/picture.jpg/x.php /app/picture.jpg/.php /app/picture.jpg%00.php \
    /app/picture.jpg%2fx.php "/app/picture.jpg;.php" /app/index.php/x /app/missing.php; do
    answer=$(ask "$url$path")
    expect "no other file runs, $path" 0 "$(grep -c 'picture was run' <<< "$answer" || true)"
    result=$(ask --output /dev/null --write-out '%{http_code}' "$url$path")
    case "$result" in
        400 | 404) ;;
        *) expect "refused, $path" "400 or 404" "$result" ;;
    esac
done

expect "script that PHP stops" 502 "$(status /app/slow.php 18080)"
kill "$fpm"
is_gone() { answers /app/ 502 18080; }
eventually is_gone
echo "ok: status 502 without PHP"
expect "files without PHP" 200 "$(status /app/picture.jpg 18080)"

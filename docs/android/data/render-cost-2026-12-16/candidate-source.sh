#!/bin/sh
# Reproduce the measured candidate tree in a clone containing the public inputs.
set -eu
start=f7feec40da2874ecf822ddb75b46566c70fd970f
git cat-file -e "$start^{commit}"
current=$start
while read -r parent expected; do
    git cat-file -e "$parent^{commit}"
    tree=$(git merge-tree --write-tree "$current" "$parent")
    if [ "$tree" != "$expected" ]; then
        printf 'Tree mismatch for %s: got %s, expected %s\n' "$parent" "$tree" "$expected" >&2
        exit 1
    fi
    current=$(printf 'Reconstruct benchmark candidate tree\n' |
        GIT_AUTHOR_DATE='2026-12-16T07:24:45Z' GIT_COMMITTER_DATE='2026-12-16T07:24:45Z' \
        git -c user.name='Benchmark reconstruction' -c user.email='replay@example.invalid' \
            -c commit.gpgsign=false commit-tree "$tree" -p "$current" -p "$parent")
done <<'MERGE_INPUTS'
978f89d874da7cb3e44072e460468985a5df9d81 be0ceee4a67e7388bb33b3d74222afc075a85316
afbe2b852c034e490ff66501225d45161ba5ad73 672b6679f793651c93d652ca790de69e695d88db
a0d1bb684d3431769716419fc847bed3ac65128d 2fae63a5aa52b09fe3c75674658e90dbcf00bc07
3451a375454b93cdb3b4e62d28fbf20b4f7f532b d3ba5aaac24fd3f9b1bb67434f25a1e612307faa
0f63fb1a980168d7e13aa94458cb20b1af055ca6 b782c7ae642f1ee27a6c6f9f9a46fd394c2f7853
decdd27661235a36888200df2d45b93bc318b2e2 f8712d9f90f8757682a38d9196d575cdd64ef5a1
14e3087f3918cd6ac28728d2b312622ec3fee0fa dd24f6efa1fe6781c6640bab8f1b55b3a9765ca0
1723b7f0908f306f18f0267f480cb424cf3cb91d c3968c098673c742a948abd532bdcbbf88b03966
10091545fed5dee047f2a6bb38655de54b156334 68b990debb1ab59f7d6b805f627d7d6e7aa69bea
d2b5eece659a97e9d92e18a2e26ff5624d35383d 11d667fe77ed6fb5e513f0c3730dc35674f63149
fd67fc615daebaeed3e63396226cb16004f45d15 d45195794469f62a5871493d6d07afef53f45400
d93364b2452cbc7b962b8304bb4d4f5fea84f1ec 5308867370eb4b62a12a2f40e7efcf2cae542c1a
de563609af24f02d0846faa7ecd53ef12ab268d2 df9912b934d2a4cffcfda56efb532444f3f887d7
MERGE_INPUTS
printf '%s\n' "$current"

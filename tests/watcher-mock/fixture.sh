set -eu
mkdir -p src
mkdir -p packaging
cp -R ../../packaging/helper packaging/
rm -rf src/watcher src/watcher.rs
cp -R ../../src/watcher ../../src/watcher.rs src/
sed -i "s|/usr/bin/systemctl|$PWD/mockctl|g" src/watcher/services.rs
sed -i "s|/usr/bin/systemctl|$PWD/mockctl|g; s|/usr/bin/pkexec|$PWD/no-pkexec|g" src/watcher/access.rs
sed -i "s|/run/dvo-service.sock|$PWD/no-helper.sock|g" src/watcher/protocol.rs
grep -q "$PWD/mockctl" src/watcher/services.rs
! grep -R -F '/usr/bin/systemctl' src/
cargo test --locked --tests -- --test-threads=1 --nocapture "$@"

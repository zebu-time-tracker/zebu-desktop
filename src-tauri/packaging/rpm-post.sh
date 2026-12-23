# Adds the Zebu package repository, so that the app updates with the system.
# Only when there is no such file: one switched off with enabled=0 stays off.
repo=/etc/yum.repos.d/zebu.repo
if [ ! -e "$repo" ] && [ -d /etc/yum.repos.d ]; then
    cat > "$repo" <<'EOF'
# Added by the zebu package, removed with it. enabled=0 switches it off.
[zebu]
name=Zebu
baseurl=https://app-downloads.zebu.work/desktop
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=file:///etc/pki/rpm-gpg/RPM-GPG-KEY-zebu
skip_if_unavailable=1
EOF
    chmod 644 "$repo"
fi
exit 0

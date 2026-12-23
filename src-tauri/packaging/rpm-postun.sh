# $1 is what is left of the package: 0 is a removal, 1 an update.
if [ "$1" = 0 ]; then
    rm -f /etc/yum.repos.d/zebu.repo
fi
exit 0

# A disposable Ubuntu machine with systemd as process 1, for the .deb check (linux_check.py).
# BASE is the Ubuntu release, pinned by digest by the check.
ARG BASE
FROM ${BASE}
ARG HTTPS_PROXY
ARG HTTP_PROXY
# An outbound proxy's certificate, when the build machine has one (empty file otherwise).
COPY proxy-ca.crt /usr/local/share/ca-certificates/proxy-ca.crt
RUN echo 'Acquire::https::CAInfo "/usr/local/share/ca-certificates/proxy-ca.crt";' > /etc/apt/apt.conf.d/99proxy-ca \
 && [ -s /usr/local/share/ca-certificates/proxy-ca.crt ] || rm /etc/apt/apt.conf.d/99proxy-ca \
 ; apt-get update -q \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends systemd systemd-sysv ca-certificates \
 && rm -rf /var/lib/apt/lists/* /etc/apt/apt.conf.d/99proxy-ca
CMD ["/sbin/init"]

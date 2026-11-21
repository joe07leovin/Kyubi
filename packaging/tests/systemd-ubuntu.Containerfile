# A disposable Ubuntu machine with systemd as process 1, for the .deb check (linux_check.py).
FROM docker.io/library/ubuntu:24.04@sha256:9a04f13b3f80ef056361e30868593b1cfd2279fe19e4081cb93a90bf56819d6a
ARG HTTPS_PROXY
ARG HTTP_PROXY
# An outbound proxy's certificate, when the build machine has one (empty file otherwise).
COPY proxy-ca.crt /usr/local/share/ca-certificates/proxy-ca.crt
RUN echo 'Acquire::https::CAInfo "/usr/local/share/ca-certificates/proxy-ca.crt";' > /etc/apt/apt.conf.d/99proxy-ca \
 && [ -s /usr/local/share/ca-certificates/proxy-ca.crt ] || rm /etc/apt/apt.conf.d/99proxy-ca \
 ; apt-get update -q \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends systemd systemd-sysv python3 ca-certificates \
 && rm -rf /var/lib/apt/lists/* /etc/apt/apt.conf.d/99proxy-ca
CMD ["/sbin/init"]

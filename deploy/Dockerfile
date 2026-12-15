# The RSSTube server as a container image: the one program and nothing else, so
# there is no system inside to keep patched. Built by scripts/build-image.sh from
# a server program that is already built (a release's own file, never a rebuild),
# and published by .github/workflows/image.yml when a release is published.
#
# The program is one file that needs nothing installed: it carries the
# certificates it trusts, and its own health check (`--check`).
FROM scratch

LABEL org.opencontainers.image.title="RSSTube Server" \
      org.opencontainers.image.description="Holds the RSSTube library for every device in the house, and is the only thing that talks to YouTube." \
      org.opencontainers.image.source="https://github.com/macasasa/rsstube-tv" \
      org.opencontainers.image.licenses="GPL-3.0-only"

COPY rsstube-server-linux-x64 /rsstube-server
# An empty folder that the server's user owns: a volume put here starts out
# writable, so a plain `docker run` works without preparing anything.
COPY --chown=568:568 data /data

# TrueNAS's own user for apps. A dataset mounted at /data must be this user's to write.
USER 568:568
# The library goes in a folder of the dataset, not its top: where every earlier
# install has it. Videos kept as files go beside it; a second dataset can be mounted there.
ENV RSSTUBE_DATA=/data/library RSSTUBE_MEDIA=/data/media RSSTUBE_LISTEN=0.0.0.0:8787
VOLUME /data
EXPOSE 8787

# Asked often while starting, so it counts as up within seconds; then twice a minute.
HEALTHCHECK --interval=30s --timeout=5s --retries=3 --start-period=30s --start-interval=2s CMD ["/rsstube-server", "--check"]
# The server is the container's one process: asked to stop, it is the one that
# hears it, and it writes what it hasn't before it goes.
ENTRYPOINT ["/rsstube-server"]

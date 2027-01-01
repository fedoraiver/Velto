// Use the SDK layout of the socket unions. Inspect only the expected process.
#include <arpa/inet.h>
#include <libproc.h>
#include <stdlib.h>
#include <sys/proc_info.h>

static int matches(const struct socket_info *s, uint16_t server, uint16_t client) {
    if (s->soi_family != AF_INET || s->soi_type != SOCK_STREAM ||
        s->soi_protocol != IPPROTO_TCP || s->soi_kind != SOCKINFO_TCP) {
        return 0;
    }
    const struct tcp_sockinfo *tcp = &s->soi_proto.pri_tcp;
    const struct in_sockinfo *ip = &tcp->tcpsi_ini;
    return tcp->tcpsi_state == TSI_S_ESTABLISHED &&
           ip->insi_laddr.ina_46.i46a_addr4.s_addr == htonl(INADDR_LOOPBACK) &&
           ip->insi_faddr.ina_46.i46a_addr4.s_addr == htonl(INADDR_LOOPBACK) &&
           ip->insi_lport == htons(server) && ip->insi_fport == htons(client);
}

int velto_owns_connection(int pid, uint16_t server, uint16_t client) {
    int bytes = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, NULL, 0);
    if (bytes <= 0 || bytes > 1024 * 1024) {
        return 0;
    }
    // Leave space for descriptors opened between the two calls.
    bytes += 32 * sizeof(struct proc_fdinfo);
    struct proc_fdinfo *fds = malloc(bytes);
    if (!fds) {
        return 0;
    }
    int n = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, fds, bytes);
    int found = 0;
    if (n > 0 && n <= bytes && n % sizeof(*fds) == 0) {
        for (size_t i = 0; i < (size_t)n / sizeof(*fds); i++) {
            if (fds[i].proc_fdtype != PROX_FDTYPE_SOCKET) {
                continue;
            }
            struct socket_fdinfo info;
            int len = proc_pidfdinfo(pid, fds[i].proc_fd, PROC_PIDFDSOCKETINFO,
                                     &info, sizeof(info));
            if (len == sizeof(info) && matches(&info.psi, server, client)) {
                found = 1;
                break;
            }
        }
    }
    free(fds);
    return found;
}

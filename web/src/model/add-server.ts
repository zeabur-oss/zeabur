// How a server joins a cluster that Zeatend set up: the ports and the commands of Zeatend's "Add
// nodes" page (https://oss.zeabur.com/docs/zeatend/operations/add-nodes). A change there comes
// here; the prompt for an agent sends it to that page instead.

export type JoinRole = "worker" | "server"

/** The distributions that take more servers. KubeSolo runs one. */
export type Joinable = "k3s" | "rke2"

export const joinable = (distribution?: string | null): distribution is Joinable =>
  distribution === "k3s" || distribution === "rke2"

export interface JoinPorts {
  toServers: string
  everyNode: string
  /** Between the servers that manage the cluster, in both directions; only when the new one does. */
  managers?: string
  /** Never open to the internet: it carries the replicas' traffic without encryption. */
  overlay: string
}

export function joinPorts(distribution: Joinable, role: JoinRole): JoinPorts {
  const [toServers, etcd, everyNode] = {
    k3s: ["6443", "2379, 2380", "10250"],
    rke2: ["9345, 6443", "2379, 2380, 2381", "10250, 9099"],
  }[distribution]
  return {
    toServers: `TCP ${toServers}`,
    everyNode: `TCP ${everyNode}`,
    ...(role === "server" && { managers: `TCP ${etcd}` }),
    overlay: "UDP 8472",
  }
}

export interface Join {
  /** Where `ssh` reaches a server that manages the cluster, and the new one. */
  existing: string
  next: string
  role: JoinRole
}

/** An address goes into commands a person runs, so it is only what a host, an address or an alias
 * of `~/.ssh/config` can be, and never an option of `ssh`. */
export const validSshAddress = (address: string) =>
  /^([A-Za-z0-9_][\w.-]*@)?[A-Za-z0-9][\w.:-]*$/.test(address)

export const NEW_SERVER = "root@NEW_SERVER"

/** The commands, run on the person's own computer. The join configuration holds the token, so it
 * goes from one server to the other and never to the screen. */
export function joinCommands({ existing, next, role }: Join) {
  const binary = "/usr/local/bin/zeatend"
  return {
    install: `ssh ${existing} cat ${binary} | ssh ${next} "sudo tee ${binary} >/dev/null && sudo chmod 755 ${binary} && zeatend --version"`,
    send: `ssh ${existing} sudo zeatend node add${role === "server" ? " --role server" : ""} | ssh ${next} sudo zeatend node join`,
    check: `ssh ${next} sudo zeatend plan`,
    apply: `ssh ${next} sudo zeatend apply`,
  }
}

/** What an agent needs; the steps, and any later change to them, are on the page. */
export const joinPrompt = ({ existing, next, role }: Join) =>
  `Add my new server to my Zeatend cluster by following https://oss.zeabur.com/docs/zeatend/operations/add-nodes.md.

Server in the cluster: ${existing}
New server: ${next}
Role: ${role}`

import { useNavigate } from "@tanstack/react-router"

import { startWith, type AddWhat } from "@/lib/adding"

/** Opens the form of a new service; `start` is the image or the repository's address it begins
 * with. */
export function useOpenAdd() {
  const navigate = useNavigate()
  return (project: string, what: AddWhat, start?: string) => {
    startWith(project, what, start)
    void navigate({ to: "/projects/$project/create/$what", params: { project, what } })
  }
}

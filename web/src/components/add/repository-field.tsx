// "Deploy from Git": the repository, picked from what the cluster's GitHub App lets the project
// build, or typed as a Git URL.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { projectGitHubAppQuery } from "@/api/github-app"
import { Segmented } from "@/components/bits"
import { FormField } from "@/components/form-field"
import { useGitRepository } from "@/components/add/git-repository"
import { GitHubConnect } from "@/components/add/github-connect"
import { useI18n, useT } from "@/i18n"
import { formatDate } from "@/lib/format"
import { grantedRepository, repositoriesOf, type GitHubRepository } from "@/model/github-app"
import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "@zeabur-oss/design-system/components/combobox"
import { Input } from "@zeabur-oss/design-system/components/input"

type Source = "github" | "url"

export interface GitHubSource {
  project: string
  status: "pending" | "error" | "success"
  repositories: GitHubRepository[]
  /** The oldest list among the installations. */
  listedAt?: string
  source: Source
  setSource: (source: Source) => void
  /** The repository picked, while the source is GitHub. */
  picked?: GitHubRepository
  setPicked: (picked: GitHubRepository | null) => void
  /** What the person chose, without the fallbacks. */
  typed: readonly unknown[]
}

/** GitHub is the first choice when the project may build from an installation; with `current`,
 * the repository a Build reads, when an installation reads it, else its URL. */
export function useGitHubSource(project: string, current = ""): GitHubSource {
  const grants = useQuery(projectGitHubAppQuery(project))
  const granted = grants.data
  const [chosen, setSource] = useState<Source>()
  const [pickedOne, setPicked] = useState<GitHubRepository | null>()
  const repositories = repositoriesOf(granted)
  const known = grantedRepository(repositories, useGitRepository(current).repo)
  const picked = pickedOne === undefined ? (known ?? null) : pickedOne
  const fallback: Source = current && !known ? "url" : "github"
  const source: Source = repositories.length > 0 ? (chosen ?? fallback) : "url"
  return {
    project,
    status: grants.status,
    repositories,
    listedAt: granted?.installations
      .map((i) => i.refreshedAt)
      .sort()
      .at(0),
    source,
    setSource,
    picked: source === "github" ? (picked ?? undefined) : undefined,
    setPicked,
    typed: [chosen, pickedOne],
  }
}

/** The repository the App reads: the one picked, or a granted one whose URL was typed. */
export function appRepository(
  github: GitHubSource,
  typed: Schemas.GitRepository | undefined,
): GitHubRepository | undefined {
  if (github.source === "github") return github.picked
  return grantedRepository(github.repositories, typed)
}

/** The picked repository's URL, or what was typed. */
export function repositoryUrl(github: GitHubSource, typed: string): string {
  if (github.source === "url") return typed
  return github.picked ? `https://github.com/${github.picked.fullName}` : ""
}

/** Where to pick from: the way to connect GitHub, or the choice between its list and an address. */
export function RepositorySource({ github }: { github: GitHubSource }) {
  const t = useT()
  if (github.status === "error")
    return <p className="type-meta text-secondary">{t("add.githubUnread")}</p>
  if (github.repositories.length === 0)
    return github.status === "success" ? <GitHubConnect project={github.project} /> : null
  return (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <span className="text-sm font-medium">{t("add.source")}</span>
      <Segmented
        label={t("add.source")}
        value={github.source}
        onChange={github.setSource}
        options={[
          { value: "github", label: t("add.source.github") },
          { value: "url", label: t("add.source.url") },
        ]}
      />
    </div>
  )
}

export function RepositoryField({
  github,
  url,
  onUrl,
  errors,
}: {
  github: GitHubSource
  url: string
  onUrl: (url: string) => void
  errors: string[]
}) {
  const t = useT()
  return (
    <FormField label={t("add.field.repository")} errors={errors}>
      {github.source === "github" ? (
        <RepositoryPicker github={github} />
      ) : (
        <Input
          size="sm"
          mono
          type="url"
          value={url}
          placeholder="https://github.com/acme/web"
          autoComplete="off"
          spellCheck={false}
          autoFocus
          onChange={(event) => {
            github.setSource("url")
            onUrl(event.target.value)
          }}
        />
      )}
    </FormField>
  )
}

function RepositoryPicker({ github }: { github: GitHubSource }) {
  const t = useT()
  return (
    <Combobox
      items={github.repositories}
      value={github.picked ?? null}
      onValueChange={(next: GitHubRepository | null) => github.setPicked(next)}
      itemToStringLabel={(r: GitHubRepository) => r.fullName}
      isItemEqualToValue={(a: GitHubRepository, b: GitHubRepository) =>
        a.installationId === b.installationId && a.fullName === b.fullName
      }
    >
      <ComboboxInput size="sm" placeholder={t("add.githubSearch")} autoFocus spellCheck={false} />
      <ComboboxContent>
        <ComboboxEmpty>{t("add.githubEmpty")}</ComboboxEmpty>
        <ComboboxList>
          {(r: GitHubRepository) => (
            <ComboboxItem key={`${r.installationId}/${r.fullName}`} value={r}>
              <span translate="no">{r.fullName}</span>
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  )
}

/** In place of the access choice: the App reads the repository. */
export function GitHubAccess({ listedAt }: { listedAt?: string }) {
  const t = useT()
  const { locale } = useI18n()
  return (
    <p className="type-meta text-muted-foreground">
      <span className="block">{t("add.githubAccess")}</span>
      {listedAt ? (
        <span className="block">{t("add.githubListed", formatDate(listedAt, locale))}</span>
      ) : null}
    </p>
  )
}

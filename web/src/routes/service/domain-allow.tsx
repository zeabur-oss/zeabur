import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import PlusIcon from "~icons/ph/plus"
import TrashIcon from "~icons/ph/trash"

import { clientAddressQuery } from "@/api/queries/networking"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import {
  allowOf,
  badAddresses,
  includesAddress,
  problemOf,
  splitAddresses,
  type Allowed,
} from "@/model/ip-limits"
import {
  AlsoFor,
  DomainDrawer,
  otherHosts,
  useReview,
  type DomainDrawerProps,
} from "@/routes/service/domain-drawer"
import { useAllowed } from "@/routes/service/domain-reads"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

type Known = Extract<Allowed, { is: "known" }>

/** Let only some addresses open the domains of an Ingress that Traefik serves. */
export default function DomainAllowDrawer(props: DomainDrawerProps) {
  const { project, onClose } = props
  const t = useT()
  const allowed = useAllowed(project, props.route)
  if (allowed.is === "known") return <AllowForm {...props} was={allowed} />
  return (
    <DomainDrawer title={t("domainPage.allowed")} onReview={onClose} onClose={onClose}>
      {allowed.is === "loading" ? (
        <Skeleton className="h-28" />
      ) : (
        <Problem error={allowed.error} what={t("refused.see", t("domainAccess.theList"))} />
      )}
    </DomainDrawer>
  )
}

function useAllowForm(props: DomainDrawerProps, was: Known) {
  const { route } = props
  const t = useT()
  const mine = useQuery(clientAddressQuery).data?.address ?? undefined
  const [on, setOn] = useState(route.ipAllow != null)
  const [typed, setTyped] = useState<string[]>()
  // A new list starts with the person's own address, so that it does not lock them out.
  const rows = typed ?? (was.cidrs.length > 0 ? was.cidrs : [mine ?? ""])
  const allow = allowOf({ name: route.name, listed: route.ipAllow != null }, was, {
    on,
    text: rows.join("\n"),
  })
  const problem = problemOf("in", on, allow.cidrs)
  const review = useReview(props, {
    title: t("domainAccess.allowPlan", route.name),
    changes: allow.changes,
    wrong: problem !== undefined,
  })
  return { ...review, on, setOn, rows, setRows: setTyped, mine, cidrs: allow.cidrs, problem }
}

type Form = ReturnType<typeof useAllowForm>

function AllowForm({ was, ...props }: DomainDrawerProps & { was: Known }) {
  const t = useT()
  const form = useAllowForm(props, was)
  return (
    <DomainDrawer title={t("domainPage.allowed")} {...form.drawer}>
      <RadioGroup
        aria-label={t("domainPage.allowed")}
        value={form.on ? "some" : "all"}
        onValueChange={(value) => form.setOn(value === "some")}
      >
        <RadioOption value="all" label={t("domainPage.everyone")} />
        <RadioOption
          value="some"
          label={t("domainAccess.allow")}
          description={t("domainAccess.allowFor")}
        />
      </RadioGroup>
      {form.on ? (
        <>
          <AddressRows form={form} />
          {form.tried && form.problem === "none" ? (
            <p role="alert" className="type-meta text-fail-strong">
              {t("ip.needOne")}
            </p>
          ) : null}
          <LockedOut form={form} />
          <p className="type-meta text-secondary">{t("ip.in.note")}</p>
        </>
      ) : null}
      <AlsoFor hosts={otherHosts(props)} />
    </DomainDrawer>
  )
}

/** The list does not have the person's own address. */
function LockedOut({ form: { mine, problem, cidrs, setRows } }: { form: Form }) {
  const t = useT()
  if (!mine || problem || cidrs.some((cidr) => includesAddress(cidr, mine))) return null
  return (
    <Alert variant="warn">
      <AlertDescription>
        <p>{t("domainAccess.lockedOut", mine)}</p>
        <Button variant="outline" size="xs" onClick={() => setRows([...cidrs, mine])}>
          {t("domainAccess.addMine")}
        </Button>
      </AlertDescription>
    </Alert>
  )
}

/** One field for each address. A pasted list becomes a field for each of its entries. */
function AddressRows({ form: { rows, setRows: onChange, mine, tried } }: { form: Form }) {
  const t = useT()
  return (
    <div className="flex flex-col items-start gap-2">
      {rows.map((row, i) => {
        const bad = tried && badAddresses(splitAddresses(row)).length > 0
        return (
          // eslint-disable-next-line react/no-array-index-key -- the rows have no identity but their place
          <div key={i} className="flex w-full flex-wrap items-center gap-2">
            <Input
              size="sm"
              mono
              className="min-w-0 flex-1"
              aria-label={t("domainAccess.address", i + 1)}
              aria-invalid={bad || undefined}
              value={row}
              placeholder="203.0.113.0/24"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => {
                const entries = splitAddresses(event.target.value)
                onChange(rows.toSpliced(i, 1, ...(entries.length > 0 ? entries : [""])))
              }}
            />
            {mine && row === mine ? (
              <span className="type-meta text-secondary">{t("domainAccess.mine")}</span>
            ) : null}
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={t("domainAccess.removeAddress", row || String(i + 1))}
              onClick={() => onChange(rows.toSpliced(i, 1))}
            >
              <TrashIcon aria-hidden="true" />
            </Button>
            {bad ? (
              <p role="alert" className="w-full type-meta text-fail-strong">
                {t("ip.bad", row)}
              </p>
            ) : null}
          </div>
        )
      })}
      <Button variant="secondary" size="sm" onClick={() => onChange([...rows, ""])}>
        <PlusIcon aria-hidden="true" data-icon="inline-start" />
        {t("domainAccess.addAddress")}
      </Button>
    </div>
  )
}

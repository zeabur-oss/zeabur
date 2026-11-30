// One database an operator runs, with a service's tabs: how it is and how to reach it, its
// members' logs, backups, events, and its settings with the operator's object as YAML.
import { useQuery } from "@tanstack/react-query";
import { getRouteApi, Link } from "@tanstack/react-router";
import { useState, type ReactNode } from "react";
import ArchiveIcon from "~icons/ph/archive";
import CaretDownIcon from "~icons/ph/caret-down";
import DatabaseIcon from "~icons/ph/database";
import DownloadSimpleIcon from "~icons/ph/download-simple";
import GearSixIcon from "~icons/ph/gear-six";
import InfoIcon from "~icons/ph/info";
import ListBulletsIcon from "~icons/ph/list-bullets";
import TerminalWindowIcon from "~icons/ph/terminal-window";
import TextAlignLeftIcon from "~icons/ph/text-align-left";
import WarningIcon from "~icons/ph/warning";

import type { Schemas } from "@/api/client";
import {
  databasesQuery,
  objectQuery,
  objectsQuery,
  projectQuery,
  queryClient,
} from "@/api/queries";
import { Ago } from "@/components/bits";
import { ConnectServices } from "@/components/connect";
import { InstallAlert } from "@/components/install-alert";
import { CopyText } from "@/components/copy-text";
import { useBackups } from "@/components/backups";
import { DocsLink } from "@/components/docs-link";
import { DatabaseState } from "@/components/databases";
import { PodList } from "@/components/pods";
import {
  CardRow,
  CardRows,
  RevealRow,
  Section,
  useReveal,
  Warnings,
} from "@/components/store-detail";
import { Diagnoses } from "@/components/diagnoses";
import { FormField, NumberInput } from "@/components/form-field";
import { GatedMenuItem, GateTip, useGate } from "@/components/gate";
import { usePlanner } from "@/components/plan/planner";
import { cn } from "@/lib/utils";
import { useNow } from "@/lib/page-visible";
import { Problem } from "@/components/problem";
import { BackupTimeField, S3Fields } from "@/components/s3-fields";
import { Schedule } from "@/components/schedule";
import { StatusPill } from "@/components/status";
import { useT } from "@/i18n";
import { useQuantityFormat } from "@/lib/quantity";
import { openDatabaseShell } from "@/lib/dock";
import type { Icon } from "@/lib/icon";
import { workloadsOf } from "@/model/database-parts";
import {
  addPerThreadCaches,
  backUpNow,
  backupsOn,
  canBackUpNow,
  connectionUri,
  DATABASE_LABEL,
  deleteDatabase,
  backupsSummary,
  backUpNowSummary,
  backsUp,
  backupsNotes,
  currentTarget,
  ownBackups,
  regionInSecret,
  turnOffBackups,
  turnOffSummary,
  writeBackups,
  backupKeys,
  daysOf,
  engineName,
  eventsOf,
  asksForBackups,
  backupNames,
  exportTool,
  exportUrl,
  fixedFolder,
  keepsEverything,
  rseqNote,
  isStalled,
  lastRun,
  removeBackup,
  removeBackupSummary,
  MADE_KINDS,
  madeObjects,
  newBackupTarget,
  presetOf,
  serverContainer,
  stateHealth,
  targetProblems,
  type BackupTarget,
  type Database,
} from "@/model/databases";
import type { Gate } from "@/model/rights";
import type { Event, Health } from "@/model/service";
import { useProjectEvents } from "@/routes/project/data";
import { FormButtons } from "@/routes/cluster/section";
import { Outside } from "@/routes/database/outside";
import { Restore, Restored } from "@/routes/database/restore";
import { DatabaseSettings } from "@/routes/database/settings";
import { databaseTabs, type DatabaseTab } from "@/routes/search";
import { StoreMenu, StoreShell, useStorePage } from "@/routes/store/shell";
import { Events, MemberLogs } from "@/routes/service/views";
import {
  Alert,
  AlertDescription,
} from "@zeabur-oss/design-system/components/alert";
import { Button } from "@zeabur-oss/design-system/components/button";
import { PageColumn } from "@zeabur-oss/design-system/components/page-column";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover";
import {
  SummaryCard,
  SummaryCardAside,
  SummaryCardCount,
  SummaryCardFact,
  SummaryCardFacts,
  SummaryCardMain,
  SummaryCardStatus,
  SummaryCardWord,
} from "@zeabur-oss/design-system/components/summary-card";
import { SwapText } from "@zeabur-oss/design-system/components/swap-text";
import { TabsContent } from "@zeabur-oss/design-system/components/tabs";
import { claimObjectLink, databaseKind } from "@/lib/place";

const route = getRouteApi("/projects/$project/databases/$engine/$name");

/** Dragonfly has no Backups tab. */
const tabsOf = (database: Database) =>
  backsUp(database.engine)
    ? databaseTabs
    : databaseTabs.filter((value) => value !== "backups");

const tabIcons: Record<DatabaseTab, Icon> = {
  overview: InfoIcon,
  logs: TextAlignLeftIcon,
  backups: ArchiveIcon,
  events: ListBulletsIcon,
  settings: GearSixIcon,
};

const tabLabel = {
  overview: "tab.overview",
  logs: "tab.logs",
  backups: "db.tab.backups",
  events: "tab.events",
  settings: "tab.settings",
} as const;

const outcomeHealth: Record<Schemas.BackupOutcome, Health> = {
  succeeded: "ok",
  partiallyFailed: "warn",
  failed: "fail",
  running: "progress",
  unknown: "idle",
};

export function DatabasePage() {
  const t = useT();
  const { project, engine, name } = route.useParams();
  const query = useQuery(databasesQuery(project));
  if (query.error)
    return (
      <Column>
        <Problem error={query.error} what={t("db.title")} />
      </Column>
    );
  if (!query.data) return null;
  const database = query.data.items.find(
    (d) => databaseKind(d) === engine && d.name === name,
  );
  if (!database)
    return (
      <Column>
        <p className="text-sm text-muted-foreground">{t("db.notFound")}</p>
        <Link
          to="/projects/$project"
          params={{ project }}
          className="text-sm hover:underline"
        >
          {t("projectSettings.back")}
        </Link>
      </Column>
    );
  const operator = query.data.operators.find(
    (o) => o.module === database.provider,
  );
  return (
    <Body
      project={project}
      database={database}
      others={query.data.items}
      backupsReadable={operator?.backups === "installed"}
      operator={operator?.component ?? undefined}
      updatedAt={query.dataUpdatedAt}
      failed={query.isRefetchError}
    />
  );
}

function Column({ children }: { children: ReactNode }) {
  return (
    <PageColumn width="content" className="my-6 md:my-8">
      {children}
    </PageColumn>
  );
}

function Body({
  project,
  database,
  others,
  backupsReadable,
  operator,
  updatedAt,
  failed,
}: {
  project: string;
  database: Database;
  others: Database[];
  backupsReadable: boolean;
  /** The component that installs the engine's operator and its backup plugin. */
  operator?: Schemas.ComponentRef;
  updatedAt: number;
  failed: boolean;
}) {
  const t = useT();
  const search = route.useSearch();
  const {
    tab,
    shown,
    gates,
    unreadable,
    deleter,
    setTab,
    setPod,
    setMode,
    logsOf,
  } = useStorePage(project, search.tab, tabsOf(database));
  const events = eventsOf(useProjectEvents(project), database);
  const shell = (pod?: string) => openDatabaseShell(project, database, pod);
  const terminalGate = gates("openTerminal");
  // What Zeabur made for the database goes with it, found by its label.
  const planDelete = async () => {
    const label = `${DATABASE_LABEL}=${database.name}`;
    const listed = await queryClient
      .query(objectsQuery(project, { kinds: MADE_KINDS, label }))
      .catch(() => undefined);
    const { gone, kept } = listed
      ? madeObjects(database, listed.items, others)
      : { gone: [], kept: [] };
    deleter.plan({
      title: t("title.delete", database.kind, database.name),
      changes: deleteDatabase(database, gone),
      notes: [
        ...(gone.length > 0 ? [t("db.delete.made")] : []),
        ...kept.map((k) => t("db.delete.kept", k.name, k.by)),
        ...(!listed || listed.unreadable.length > 0
          ? [t("db.delete.unlisted", label)]
          : []),
      ],
    });
  };

  return (
    <StoreShell
      project={project}
      icon={DatabaseIcon}
      name={database.name}
      state={<DatabaseState database={database} size="md" />}
      kind={`${engineName(database.engine)}${database.version ? ` ${database.version}` : ""}`}
      created={database.createdAt}
      updatedAt={updatedAt}
      failed={failed}
      tab={tab}
      tabs={shown.map((value) => ({
        value,
        icon: tabIcons[value],
        label: t(tabLabel[value]),
      }))}
      tabsLabel={t("db.tabs")}
      onTab={setTab}
      actions={
        <>
          {backupsOn(database) ? (
            <BackUpNow project={project} database={database} />
          ) : null}
          <GateTip gate={terminalGate} className="max-sm:hidden">
            <Button
              variant="outline"
              size="sm"
              className="max-sm:hidden"
              onClick={() => shell(search.pod)}
            >
              <TerminalWindowIcon aria-hidden="true" data-icon="inline-start" />
              {t("tab.terminal")}
            </Button>
          </GateTip>
          <GateTip gate={terminalGate} className="sm:hidden">
            <Button
              variant="outline"
              size="icon-sm"
              className="sm:hidden"
              aria-label={t("tab.terminal")}
              onClick={() => shell(search.pod)}
            >
              <TerminalWindowIcon aria-hidden="true" />
            </Button>
          </GateTip>
          <DatabaseMenu
            project={project}
            database={database}
            deleteGate={gates("changeDatabases")}
            onDelete={() => void planDelete()}
          />
        </>
      }
    >
      <TabsContent value="overview">
        {tab === "overview" ? (
          <Overview
            project={project}
            database={database}
            events={events}
            onEvents={() => setTab("events")}
            onLogs={logsOf}
          />
        ) : null}
      </TabsContent>
      <TabsContent
        value="logs"
        className={tab === "logs" ? "flex min-h-0 flex-col" : undefined}
      >
        {tab === "logs" ? (
          <MemberLogs
            project={project}
            source={{
              name: database.name,
              pods: database.pods,
              containers: [serverContainer[database.engine]],
              shell,
            }}
            pod={search.pod}
            onPodChange={setPod}
          />
        ) : null}
      </TabsContent>
      <TabsContent value="backups">
        {tab === "backups" ? (
          <Backups
            project={project}
            database={database}
            readable={backupsReadable}
            operator={operator}
          />
        ) : null}
      </TabsContent>
      <TabsContent value="events">
        {tab === "events" ? (
          <Events
            events={events}
            pod={search.pod}
            unreadable={unreadable}
            onPod={setPod}
          />
        ) : null}
      </TabsContent>
      <TabsContent value="settings">
        {tab === "settings" ? (
          <DatabaseSettings
            project={project}
            database={database}
            mode={search.mode}
            onMode={setMode}
          />
        ) : null}
      </TabsContent>
      {deleter.dialog}
    </StoreShell>
  );
}

/** A dump through the person's own exec into the database's pod. */
function ExportItem({
  project,
  database,
}: {
  project: string;
  database: Database;
}) {
  const t = useT();
  const terminalGate = useGate(project, "openTerminal");
  const secretsGate = useGate(project, "readSecrets");
  const tool = exportTool[database.engine];
  if (!tool) return null;
  // MOCO's dump reads moco-writable's password from its Secret.
  const gate =
    terminalGate.open && database.engine === "mysql"
      ? secretsGate
      : terminalGate;
  return (
    <GatedMenuItem
      gate={gate}
      render={<a href={exportUrl(project, database)} download />}
    >
      <DownloadSimpleIcon aria-hidden="true" />
      <span className="flex min-w-0 flex-col">
        {t("db.export")}
        <span className="type-meta text-muted-foreground">
          {t("db.exportHint", tool)}
        </span>
      </span>
    </GatedMenuItem>
  );
}

function BackUpNow({
  project,
  database,
}: {
  project: string;
  database: Database;
}) {
  const t = useT();
  const planner = usePlanner(project);
  const gate = useGate(project, "backUpDatabases");
  const starting = !database.backups.ready;
  const reason = database.backups.archiveFailure
    ? t("db.backup.archiveFailing")
    : starting
      ? t("db.backup.starting")
      : undefined;
  if (!canBackUpNow(database.engine)) return null;
  const plan = () =>
    planner.plan({
      title: t("db.backup.planNow", database.name),
      changes: backUpNow(database, new Date()),
      summary: backUpNowSummary(t, database),
    });
  return (
    <>
      {starting ? (
        <span
          id="db-backups-starting"
          className="type-meta text-muted-foreground max-sm:hidden"
        >
          {reason}
        </span>
      ) : null}
      <GateTip gate={gate} className="max-sm:hidden">
        <Button
          variant="outline"
          size="sm"
          className="max-sm:hidden"
          disabled={starting}
          aria-describedby={starting ? "db-backups-starting" : undefined}
          onClick={plan}
        >
          <ArchiveIcon aria-hidden="true" data-icon="inline-start" />
          {t("db.backup.now")}
        </Button>
      </GateTip>
      <GateTip gate={gate} className="sm:hidden">
        <Button
          variant="outline"
          size="icon-sm"
          className="sm:hidden"
          disabled={starting}
          aria-label={t("db.backup.now")}
          title={reason}
          onClick={plan}
        >
          <ArchiveIcon aria-hidden="true" />
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  );
}

function LastBackup({ database }: { database: Database }) {
  const t = useT();
  const run = lastRun(database);
  const now = useNow(60_000);
  if (!run)
    return (
      <span className="text-muted-foreground">
        {backupsOn(database) ? t("db.backup.noRun") : t("db.backup.none")}
      </span>
    );
  const stalled = isStalled(database, run, now);
  return (
    <>
      <StatusPill
        health={stalled ? "warn" : outcomeHealth[run.outcome]}
        size="sm"
      >
        {stalled ? t("db.backup.stalled") : t(`backups.${run.outcome}`)}
      </StatusPill>
      <Ago iso={run.finishedAt ?? run.startedAt} />
    </>
  );
}

function storageOf(
  database: Database,
  amount: (raw: string, dimension: "bytes") => string,
) {
  if (!database.storage) return "—";
  const each = amount(database.storage, "bytes");
  return database.members > 1 ? `${database.members} × ${each}` : each;
}

/** The newest warnings, as a service's overview shows them, and the way to all events. */
function Overview({
  project,
  database,
  events,
  onEvents,
  onLogs,
}: {
  project: string;
  database: Database;
  events: Event[];
  onEvents: () => void;
  onLogs: (pod: string) => void;
}) {
  const t = useT();
  const { amount } = useQuantityFormat();
  const preset = presetOf(database.engine, database.resources);
  return (
    <div className="flex flex-col gap-7">
      <Restored project={project} database={database} />
      <SummaryCard>
        <SummaryCardMain>
          <SummaryCardStatus tone={stateHealth[database.state]}>
            <SummaryCardWord>{t(`db.state.${database.state}`)}</SummaryCardWord>
          </SummaryCardStatus>
          <SummaryCardFacts>
            <SummaryCardFact label={t("db.fact.members")}>
              <Members project={project} database={database} onLogs={onLogs} />
            </SummaryCardFact>
            {database.primary ? (
              <SummaryCardFact label={t("db.fact.primary")}>
                <span className="truncate type-mono" translate="no">
                  {database.primary}
                </span>
              </SummaryCardFact>
            ) : null}
            <SummaryCardFact label={t("db.fact.version")}>
              <span
                className="truncate"
                translate="no"
                title={database.image ?? undefined}
              >
                {database.version ?? "—"}
              </span>
            </SummaryCardFact>
            <SummaryCardFact label={t("db.fact.storage")}>
              <span translate="no">{storageOf(database, amount)}</span>
            </SummaryCardFact>
            <SummaryCardFact label={t("db.fact.size")}>
              {preset ? t(`db.size.${preset}`) : t("db.fact.custom")}
            </SummaryCardFact>
            <SummaryCardFact label={t("db.backup.last")}>
              <LastBackup database={database} />
            </SummaryCardFact>
          </SummaryCardFacts>
        </SummaryCardMain>
        {database.message && database.state !== "ready" ? (
          <SummaryCardAside>
            <p className="type-meta text-muted-foreground">
              {t("db.fact.operator")}
            </p>
            <p className="text-sm wrap-anywhere">{database.message}</p>
          </SummaryCardAside>
        ) : null}
      </SummaryCard>
      <Cautions project={project} database={database} />
      <Warnings events={events} onEvents={onEvents} />
      <Connection project={project} database={database} />
      <Outside project={project} database={database} />
    </div>
  );
}

/** The pods and volumes the database owns, as the service page lists its replicas. */
function Members({
  project,
  database,
  onLogs,
}: {
  project: string;
  database: Database;
  onLogs: (pod: string) => void;
}) {
  const t = useT();
  return (
    <Popover>
      <PopoverTrigger
        render={
          <SummaryCardCount
            aria-label={t("db.membersReady", database.ready, database.members)}
          />
        }
      >
        <SwapText variant="number">{`${database.ready}/${database.members}`}</SwapText>
        <CaretDownIcon aria-hidden="true" />
      </PopoverTrigger>
      <PopoverContent>
        <PodList project={project} pods={database.pods} onLogs={onLogs} />
        {database.claims.length > 0 ? (
          <div className="mt-1 border-t border-v2-border pt-1">
            <p className="px-2 py-1.5 type-meta text-muted-foreground">
              {t("storage.title")}
            </p>
            <ul className="flex flex-col">
              {database.claims.map((claim) => (
                <li
                  key={claim}
                  className="flex min-w-0 items-center gap-2 px-2 py-1.5 text-xs"
                >
                  <span
                    className="min-w-0 flex-1 truncate font-mono"
                    translate="no"
                  >
                    {claim}
                  </span>
                  <Link
                    {...claimObjectLink(project, claim)}
                    className="shrink-0 rounded px-1 text-muted-foreground hit-area hover:bg-muted hover:text-foreground"
                    aria-label={t("yaml.label", claim)}
                  >
                    {t("pod.yaml")}
                  </Link>
                </li>
              ))}
            </ul>
          </div>
        ) : null}
      </PopoverContent>
    </Popover>
  );
}

/** The page's menu. A database Zeabur did not create can be copied, but not deleted or
 * exported. */
function DatabaseMenu({
  project,
  database,
  deleteGate,
  onDelete,
}: {
  project: string;
  database: Database;
  deleteGate: Gate;
  onDelete: () => void;
}) {
  const t = useT();
  const copy = `${database.resource}/${database.name}`;
  if (database.unmanaged) return <StoreMenu copy={copy} />;
  return (
    <StoreMenu
      copy={copy}
      deleteGate={deleteGate}
      deleteLabel={t("db.delete")}
      onDelete={onDelete}
    >
      <ExportItem project={project} database={database} />
    </StoreMenu>
  );
}

/** Warnings about this database and the services under it. */
function Cautions({
  project,
  database,
}: {
  project: string;
  database: Database;
}) {
  const t = useT();
  const whole = useQuery(projectQuery(project)).data;
  const troubled = whole
    ? workloadsOf(database, whole).find((s) => (s.diagnoses?.length ?? 0) > 0)
    : undefined;
  return (
    <>
      {database.members === 1 ? (
        <Alert variant="warn">
          <WarningIcon aria-hidden="true" />
          <AlertDescription>
            {t("db.noRedundancy", !asksForBackups(database))}
          </AlertDescription>
        </Alert>
      ) : null}
      {troubled ? (
        <Diagnoses
          diagnoses={troubled.diagnoses}
          service={troubled}
          project={project}
        />
      ) : null}
      <RseqNote project={project} database={database} />
      {database.engine === "dragonfly" && !database.app ? (
        <Alert variant="warn">
          <WarningIcon aria-hidden="true" />
          <AlertDescription>
            {t("db.noAuth", engineName(database.engine))}
          </AlertDescription>
        </Alert>
      ) : null}
    </>
  );
}

/** MongoDB 8, which needs per-thread caches to start on some kernels. */
function RseqNote({
  project,
  database,
}: {
  project: string;
  database: Database;
}) {
  const t = useT();
  const gate = useGate(project, "changeDatabases");
  const planner = usePlanner(project);
  const note = rseqNote(database);
  if (!note) return null;
  if (note === "set")
    return (
      <Alert variant="warn">
        <WarningIcon aria-hidden="true" />
        <AlertDescription>{t("db.rseq.set")}</AlertDescription>
      </Alert>
    );
  return (
    <>
      <Alert variant="warn">
        <WarningIcon aria-hidden="true" />
        <AlertDescription>
          <p>{t("db.rseq.missing")}</p>
          <GateTip gate={gate}>
            <Button
              variant="outline"
              size="sm"
              onClick={() =>
                planner.plan({
                  title: t("db.rseq.plan", database.name),
                  changes: addPerThreadCaches(database),
                  summary: {
                    lines: [t("db.rseq.said", database.name)],
                    action: t("db.rseq.fix"),
                  },
                })
              }
            >
              {t("db.rseq.fix")}
            </Button>
          </GateTip>
        </AlertDescription>
      </Alert>
      {planner.dialog}
    </>
  );
}

function Connection({
  project,
  database,
}: {
  project: string;
  database: Database;
}) {
  const t = useT();
  const c = database.connection;
  const revealed = useReveal(project, c.secret);
  const secret = revealed.secret;
  const password = secret?.values?.[c.passwordKey]?.value;
  const username =
    c.username ??
    (c.usernameKey ? secret?.values?.[c.usernameKey]?.value : undefined);
  const uri = connectionUri(
    { ...database, connection: { ...c, username } },
    password,
  );
  const mono = (text: string) => (
    <span className="min-w-0 truncate type-mono" translate="no">
      {text}
    </span>
  );
  return (
    <Section id="db-connect" title={t("db.connect")}>
      <ConnectServices project={project} database={database} />
      <p className="type-meta text-muted-foreground">{t("db.inCluster")}</p>
      <NoAppDatabase database={database} />
      <CardRows>
        <CardRow label={t("db.host")}>
          {mono(c.host)}
          <CopyText value={() => c.host} label={t("common.copy")} />
        </CardRow>
        <CardRow label={t("db.port")}>{mono(String(c.port))}</CardRow>
        {c.database ? (
          <CardRow label={t("db.database")}>{mono(c.database)}</CardRow>
        ) : null}
        <UsernameRow connection={c}>
          {username ? mono(username) : <InSecret secret={c.secret} />}
        </UsernameRow>
        <RevealRow
          label={t("db.password")}
          value={password}
          reveal={revealed}
        />
        <CardRow label={t("db.uri")}>
          {mono(uri)}
          <CopyText value={() => uri} label={t("common.copy")} />
        </CardRow>
      </CardRows>
      {secret?.problem ? (
        <Problem problem={secret.problem} what={c.secret} />
      ) : null}
    </Section>
  );
}

/** A MOCO cluster made outside Zeabur has no app database. */
function NoAppDatabase({ database }: { database: Database }) {
  const t = useT();
  if (database.engine !== "mysql" || database.connection.database) return null;
  return (
    <p className="type-meta text-muted-foreground">{t("db.noDatabase")}</p>
  );
}

/** Dragonfly has no username to show. */
function UsernameRow({
  connection,
  children,
}: {
  connection: Database["connection"];
  children: ReactNode;
}) {
  const t = useT();
  if (!connection.username && !connection.usernameKey) return null;
  return <CardRow label={t("db.username")}>{children}</CardRow>;
}

function InSecret({ secret }: { secret: string }) {
  const t = useT();
  return (
    <span className="type-meta text-muted-foreground">
      {t("db.inSecret", secret)}
    </span>
  );
}

function Backups({
  project,
  database,
  readable,
  operator,
}: {
  project: string;
  database: Database;
  readable: boolean;
  operator?: Schemas.ComponentRef;
}) {
  const t = useT();
  const store = database.backups.store;
  const on = backupsOn(database);
  const pluginMissing =
    database.engine === "postgresql" && !readable && operator;
  if (database.unmanaged)
    return (
      <Alert>
        <InfoIcon aria-hidden="true" />
        <AlertDescription>{t("db.backup.unmanaged")}</AlertDescription>
      </Alert>
    );
  return (
    <div className="flex flex-col gap-7">
      {pluginMissing ? (
        <InstallAlert
          variant="warn"
          icon={<WarningIcon aria-hidden="true" />}
          text={t("db.backup.pluginMissing")}
          components={[operator]}
        />
      ) : null}
      <ArchiveFailure failure={database.backups.archiveFailure} />
      {on && store ? (
        <Target project={project} database={database} />
      ) : pluginMissing ? null : (
        <SetUp project={project} database={database} />
      )}
      <Runs project={project} database={database} />
      <Section id="db-restore" title={t("db.restore.action")}>
        <Restore project={project} database={database} />
      </Section>
    </div>
  );
}

/** Why the write-ahead log does not reach the backup destination, in the operator's words. */
function ArchiveFailure({
  failure,
}: {
  failure: Database["backups"]["archiveFailure"];
}) {
  const t = useT();
  if (!failure) return null;
  return (
    <Alert variant="destructive" role="alert">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>
        <p>{t("db.backup.archiveFailed")}</p>
        {failure.message ? (
          <p className="type-mono wrap-anywhere" translate="no">
            {failure.message}
          </p>
        ) : null}
        {failure.destination ? (
          <p className="wrap-anywhere">
            <span className="type-meta">{t("db.backup.destination")}</span>{" "}
            <span className="type-mono" translate="no">
              {failure.destination}
            </span>
          </p>
        ) : null}
        <p className="type-meta">{t("db.backup.archiveHint")}</p>
        {failure.since ? (
          <p className="type-meta">
            {t("db.backup.archiveSince")} <Ago iso={failure.since} />
          </p>
        ) : null}
      </AlertDescription>
    </Alert>
  );
}

/** How long the destination keeps backups, as each operator counts it. */
function useRetention(database: Database) {
  const t = useT();
  const retention = database.backups.store?.retention;
  if (!retention)
    return keepsEverything(database.engine)
      ? t("db.backup.keepsEverything")
      : "—";
  if (database.engine === "mongodb")
    return t("db.backup.retentionCount", retention);
  const days = daysOf(retention);
  return days === undefined ? retention : t("db.backup.retentionDays", days);
}

function Target({
  project,
  database,
}: {
  project: string;
  database: Database;
}) {
  const t = useT();
  const [editing, setEditing] = useState(false);
  const planner = usePlanner(project);
  const gate = useGate(project, "changeDatabases");
  const store = database.backups.store;
  if (!store) return null;
  const turnOff = () =>
    planner.plan({
      title: t("db.backup.planOff", database.name),
      changes: turnOffBackups(database),
      summary: turnOffSummary(t, database),
    });
  return (
    <Section
      id="db-target"
      title={t("db.backup.destination")}
      action={
        ownBackups(database) && !editing ? (
          <div className="flex gap-2">
            <GateTip gate={gate}>
              <Button size="xs" variant="ghost" onClick={turnOff}>
                {t("db.backup.turnOff")}
              </Button>
            </GateTip>
            <GateTip gate={gate}>
              <Button
                size="xs"
                variant="outline"
                onClick={() => setEditing(true)}
              >
                {t("db.backup.edit")}
              </Button>
            </GateTip>
          </div>
        ) : null
      }
    >
      {editing ? (
        <BackupForm
          project={project}
          database={database}
          onCancel={() => setEditing(false)}
        />
      ) : (
        <TargetRows project={project} database={database} store={store} />
      )}
      {planner.dialog}
    </Section>
  );
}

function TargetRows({
  project,
  database,
  store,
}: {
  project: string;
  database: Database;
  store: NonNullable<Database["backups"]["store"]>;
}) {
  const t = useT();
  const retention = useRetention(database);
  const note =
    database.engine === "postgresql" ? "db.backup.walNote" : undefined;
  return (
    <>
      <CardRows>
        <CardRow label={t("db.backup.destination")}>
          <span className="min-w-0 truncate type-mono" translate="no">
            {store.destination ?? store.name}
          </span>
        </CardRow>
        {store.endpoint ? (
          <CardRow label={t("db.backup.endpointFact")}>
            <span className="min-w-0 truncate type-mono" translate="no">
              {store.endpoint}
            </span>
          </CardRow>
        ) : null}
        <CardRow label={t("db.backup.schedule")}>
          {database.backups.schedules.length === 0 ? (
            <span className="text-muted-foreground">
              {t("db.backup.unscheduled")}
            </span>
          ) : (
            database.backups.schedules.map((s) => (
              <span key={s.name} className="flex items-center gap-2">
                <Schedule cron={s.cron} />
                {s.paused ? (
                  <StatusPill health="idle" size="sm" dot={false}>
                    {t("backups.paused")}
                  </StatusPill>
                ) : null}
              </span>
            ))
          )}
        </CardRow>
        <CardRow label={t("db.backup.retention")}>{retention}</CardRow>
        <KeysFrom
          project={project}
          secret={store.secret ?? backupNames(database.name).secret}
        />
      </CardRows>
      {note ? (
        <p className="type-meta text-muted-foreground">{t(note)}</p>
      ) : null}
    </>
  );
}

/** The S3 destination the keys were copied from, when they were. */
function KeysFrom({ project, secret }: { project: string; secret: string }) {
  const t = useT();
  const from = useBackups(project).data?.keysFrom[secret];
  return from ? (
    <CardRow label={t("clusterBackups.kube.keys")}>
      {t("s3d.from", from)}
    </CardRow>
  ) : null;
}

function Runs({ project, database }: { project: string; database: Database }) {
  const t = useT();
  const planner = usePlanner(project);
  const gate = useGate(project, "backUpDatabases");
  const now = useNow(60_000);
  const runs = database.backups.runs;
  return (
    <Section id="db-runs" title={t("db.backup.runs")}>
      {runs.length === 0 ? (
        <p className="type-meta text-muted-foreground">
          {t("db.backup.noRun")}
        </p>
      ) : (
        <ul className="flex flex-col">
          {runs.map((r) => {
            const stalled = isStalled(database, r, now);
            const note = stalled ? t("db.backup.stalledNote") : r.message;
            return (
              <li
                key={r.name}
                className="flex flex-wrap items-center gap-x-2.5 gap-y-1.5 border-t border-rule py-2.5"
              >
                <div className="flex min-w-48 flex-1 flex-col">
                  <span className="truncate type-mono" translate="no">
                    {r.name}
                  </span>
                  {note ? (
                    <span
                      className={cn(
                        "type-meta text-muted-foreground",
                        !stalled && "truncate",
                      )}
                      title={note}
                    >
                      {note}
                    </span>
                  ) : null}
                </div>
                <StatusPill
                  health={stalled ? "warn" : outcomeHealth[r.outcome]}
                  size="sm"
                >
                  {stalled ? t("db.backup.stalled") : t(`backups.${r.outcome}`)}
                </StatusPill>
                {stalled ? (
                  <GateTip gate={gate}>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() =>
                        planner.plan({
                          title: t("db.backup.removeTitle", r.name),
                          changes: removeBackup(r),
                          summary: removeBackupSummary(t, r),
                        })
                      }
                    >
                      {t("db.backup.remove")}
                    </Button>
                  </GateTip>
                ) : null}
                <Ago
                  iso={r.finishedAt ?? r.startedAt}
                  className="w-20 shrink-0 text-right type-meta text-muted-foreground max-sm:w-auto max-sm:text-left"
                />
              </li>
            );
          })}
        </ul>
      )}
      {planner.dialog}
    </Section>
  );
}

function SetUp({ project, database }: { project: string; database: Database }) {
  const t = useT();
  const store = database.backups.store;
  return (
    <Section id="db-setup" title={t("db.backup.setUp")}>
      <div className="flex flex-col gap-1.5">
        {store && ownBackups(database) ? (
          <p className="text-sm text-muted-foreground">
            {t("db.backup.offBody")}
          </p>
        ) : (
          <>
            {store ? (
              <p className="type-meta text-muted-foreground">
                {t("db.backup.storeIdle", store.name)}
              </p>
            ) : null}
            <p className="text-sm text-muted-foreground">
              {t("db.backup.setUpBody")}
            </p>
          </>
        )}
        <DocsLink page="cluster/s3-destinations">
          {t("db.backup.getBucket")}
        </DocsLink>
      </div>
      <BackupForm project={project} database={database} />
    </Section>
  );
}

/** Sets up backups, or changes them. A form for changes starts as the backups are, without
 * the keys. */
function BackupForm({
  project,
  database,
  onCancel,
}: {
  project: string;
  database: Database;
  onCancel?: () => void;
}) {
  const t = useT();
  const [target, setTarget] = useState<BackupTarget>(() =>
    ownBackups(database) ? currentTarget(database) : newBackupTarget(),
  );
  const [tried, setTried] = useState(false);
  const planner = usePlanner(project, onCancel);
  const gate = useGate(project, "changeDatabases");
  const secret = backupNames(database.name).secret;
  const saved = useQuery({
    ...objectQuery(project, {
      group: "",
      version: "v1",
      resource: "secrets",
      name: secret,
    }),
    retry: false,
  }).data;
  const secrets = useQuery(
    objectsQuery(project, { kinds: ["core/secrets"] }),
  ).data;
  const { keysExist, regionSaved } = backupKeys(
    database,
    saved?.secretData ?? undefined,
    secrets,
  );
  const problems = targetProblems(target, keysExist);
  const review = () => {
    setTried(true);
    if (problems.length > 0) return;
    planner.plan({
      title: t(
        backupsOn(database) ? "db.backup.planEdit" : "db.backup.plan",
        database.name,
      ),
      changes: writeBackups(database, target, keysExist, regionSaved),
      summary: backupsSummary(t, database, target, keysExist),
      notes: backupsNotes(t, database, target),
    });
  };
  const set = (patch: Partial<BackupTarget>) =>
    setTarget((v) => ({ ...v, ...patch }));
  const error = (problem: (typeof problems)[number]) =>
    tried && problems.includes(problem)
      ? [t(`db.backup.problem.${problem}`)]
      : [];
  return (
    <>
      <form
        className="flex flex-col gap-4 rounded-xl border border-main bg-card p-5"
        onSubmit={(event) => {
          event.preventDefault();
          review();
        }}
      >
        <S3Fields
          target={target}
          set={set}
          errors={error}
          folder={fixedFolder(database.engine) ? undefined : database.name}
          folderHint={t("db.backup.pathHint")}
          keysHint={keysExist ? t("db.backup.keepKeys", secret) : undefined}
          regionHint={
            regionSaved && regionInSecret(database.engine)
              ? t("db.backup.keepRegion")
              : undefined
          }
        >
          <BackupTimeField
            value={target.time}
            onChange={(time) => set({ time })}
          />
          {keepsEverything(database.engine) ? null : (
            <FormField label={t("db.backup.keep")} errors={error("keep")}>
              <NumberInput
                size="sm"
                value={target.keepDays}
                onValue={(keepDays) => set({ keepDays })}
              />
            </FormField>
          )}
        </S3Fields>
        <FormNotes project={project} database={database} />
        <FormButtons gate={gate} onCancel={onCancel} />
      </form>
      {planner.dialog}
    </>
  );
}

function FormNotes({
  project,
  database,
}: {
  project: string;
  database: Database;
}) {
  const t = useT();
  return (
    <>
      {fixedFolder(database.engine) ? (
        <p className="type-meta text-muted-foreground">
          {t("db.backup.fixedFolder", `moco/${project}/${database.name}`)}
        </p>
      ) : null}
      {keepsEverything(database.engine) ? (
        <p className="type-meta text-muted-foreground">
          {t("db.backup.keepsEverything")}
        </p>
      ) : null}
    </>
  );
}

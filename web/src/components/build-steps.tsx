// A build run's steps, as the server read them from the build's log or the run's status.
import { useState } from "react"
import CaretDownIcon from "~icons/ph/caret-down"

import { StatusDot } from "@/components/status"
import { Card } from "@zeabur-oss/design-system/components/card"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useT, type Translate } from "@/i18n"
import { stepHealth, type BuildStep, type BuildSteps } from "@/model/builds"

/** What a step's row says on its right: cached, how long it took, or that it runs or stopped. */
function stepFact(t: Translate, step: BuildStep, finished: boolean) {
  if (step.cached) return t("builds.stepCached")
  if (step.seconds !== null && step.seconds !== undefined) return t("builds.stepTook", step.seconds)
  if (step.state === "running") return t(finished ? "builds.stepStopped" : "builds.stepRunning")
  return undefined
}

function StepRow({ step, finished }: { step: BuildStep; finished: boolean }) {
  const t = useT()
  const [open, setOpen] = useState(step.state === "failed")
  const [state, setState] = useState(step.state)
  if (state !== step.state) {
    setState(step.state)
    if (step.state === "failed") setOpen(true)
  }
  const fact = stepFact(t, step, finished)
  const head = (
    <>
      <StatusDot health={stepHealth(step, finished)} />
      <span className="min-w-0 flex-1 truncate font-mono text-xs" title={step.name} translate="no">
        {step.name}
      </span>
      {fact ? (
        <span className="shrink-0 text-xs font-normal text-secondary tabular-nums">{fact}</span>
      ) : null}
    </>
  )
  if (step.lines.length === 0 && !step.message)
    return <div className="flex items-center gap-4 px-5 py-3 text-sm">{head}</div>
  return (
    <Collapsible open={open} onOpenChange={setOpen}>
      <CollapsibleTrigger variant="row">
        {head}
        <CaretDownIcon aria-hidden="true" />
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-2 px-5 pb-4">
          {step.message ? (
            <p className="text-sm break-words text-fail-strong" lang="en" translate="no">
              {step.message}
            </p>
          ) : null}
          {step.lines.length > 0 ? (
            <pre
              className="max-h-96 overflow-auto rounded-lg border border-main bg-muted p-3 font-mono text-xs leading-5 text-main"
              translate="no"
            >
              {step.omittedLines > 0 ? `${t("builds.earlierLines", step.omittedLines)}\n` : ""}
              {step.lines.join("\n")}
            </pre>
          ) : null}
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** buildctl's own lines that name no step, such as its final `error:`. */
function Messages({ messages }: { messages: string[] }) {
  if (messages.length === 0) return null
  return (
    <pre
      className="max-h-96 overflow-auto rounded-lg border border-main bg-muted p-3 font-mono text-xs leading-5 break-words whitespace-pre-wrap text-main"
      lang="en"
      translate="no"
    >
      {messages.join("\n")}
    </pre>
  )
}

/** The steps of a run, in the order they started; the failed one opens with its error. */
export function StepList({ steps, finished }: { steps: BuildSteps; finished: boolean }) {
  const t = useT()
  if (steps.steps.length === 0)
    return (
      <div className="flex flex-col gap-2">
        <p className="text-sm text-secondary">
          {t(finished ? "builds.noSteps" : "builds.noStepsYet")}
        </p>
        <Messages messages={steps.messages} />
      </div>
    )
  return (
    <div className="flex flex-col gap-2">
      {steps.omittedSteps > 0 ? (
        <p className="text-xs text-secondary">{t("builds.earlierSteps", steps.omittedSteps)}</p>
      ) : null}
      <Card variant="list" className="max-h-160 overflow-y-auto">
        {steps.steps.map((step, i) => (
          // A name can come twice, once per buildctl run.
          <StepRow key={`${i}-${step.name}`} step={step} finished={finished} />
        ))}
      </Card>
      <Messages messages={steps.messages} />
    </div>
  )
}

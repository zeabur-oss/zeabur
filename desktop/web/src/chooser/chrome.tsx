import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import FileIcon from "~icons/ph/file-text"

import { useI18n } from "@/i18n"

import { LanguageSelect } from "./language"
import { SettingsButton } from "./settings"
import { AboutMenu, UpdateButton } from "./update"

export function FirstRun({ addFiles }: { addFiles: () => void }) {
  const { t } = useI18n()
  const path = navigator.userAgent.includes("Windows")
    ? "%USERPROFILE%\\.kube\\config"
    : "~/.kube/config"
  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <div className="flex items-center justify-end gap-2 p-3">
        <div>
          <UpdateButton />
        </div>
        <AboutMenu />
        <SettingsButton />
        <LanguageSelect size="sm" />
      </div>
      <Empty className="flex-1">
        <EmptyHeader>
          <EmptyMedia>
            <Illustration kind="empty" />
          </EmptyMedia>
          <EmptyTitle>{t("desktop.firstTitle")}</EmptyTitle>
          <EmptyDescription>{t("desktop.firstBody", path)}</EmptyDescription>
        </EmptyHeader>
        <EmptyContent>
          <Button onClick={addFiles}>
            <FileIcon aria-hidden="true" />
            {t("desktop.addFiles")}
          </Button>
        </EmptyContent>
      </Empty>
    </div>
  )
}

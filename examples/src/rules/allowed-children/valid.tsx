import { Tabs, TabsList, TabsPanel, TabsTrigger } from "@/design-system/tabs";

const sections = [
  { id: "general", label: "General" },
  { id: "billing", label: "Billing" },
];

export function Settings({ canInvite }: { canInvite: boolean }) {
  return (
    <Tabs>
      <TabsList>
        {sections.map((section) => (
          <TabsTrigger key={section.id} value={section.id}>
            {section.label}
          </TabsTrigger>
        ))}
        {canInvite && <TabsTrigger value="members">Members</TabsTrigger>}
      </TabsList>
      <TabsPanel value="general">…</TabsPanel>
    </Tabs>
  );
}

/** Wrappers that pass children through aren't checked. */
export function SettingsTabs({ children }: { children?: unknown }) {
  return <TabsList>{children}</TabsList>;
}

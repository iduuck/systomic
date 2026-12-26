import { Tabs, TabsList, TabsPanel, TabsTrigger } from "@/design-system/tabs";

export function Settings() {
  return (
    <Tabs>
      <TabsList>
        <TabsTrigger value="general">General</TabsTrigger>
        {/* expect-next-line: systomic/allowed-children */}
        <div>
          <TabsTrigger value="billing">Billing</TabsTrigger>
        </div>
      </TabsList>
      <TabsPanel value="general">…</TabsPanel>
    </Tabs>
  );
}

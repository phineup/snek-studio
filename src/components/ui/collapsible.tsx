// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.
// Based on shadcn/ui (https://ui.shadcn.com), Copyright (c) 2023 shadcn, MIT License.

"use client"

import * as React from "react"
import {
  CollapsiblePanel as CollapsiblePanelPrimitive,
  Collapsible as CollapsiblePrimitive,
  CollapsibleTrigger as CollapsibleTriggerPrimitive,
} from "@ui-sdk/react/collapsible"

function Collapsible({
  ...props
}: React.ComponentProps<typeof CollapsiblePrimitive>) {
  return <CollapsiblePrimitive {...props} />
}

function CollapsibleTrigger({
  ...props
}: React.ComponentProps<typeof CollapsibleTriggerPrimitive>) {
  return <CollapsibleTriggerPrimitive {...props} />
}

function CollapsibleContent({
  ...props
}: React.ComponentProps<typeof CollapsiblePanelPrimitive>) {
  return <CollapsiblePanelPrimitive {...props} />
}

export { Collapsible, CollapsibleTrigger, CollapsibleContent }

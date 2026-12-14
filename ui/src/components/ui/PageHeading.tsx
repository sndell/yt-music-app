import type { ReactNode } from "react";

export const PageHeading = ({ children }: { children: ReactNode }) => (
  <h1 className="pb-4 text-2xl font-bold tracking-tight">{children}</h1>
);

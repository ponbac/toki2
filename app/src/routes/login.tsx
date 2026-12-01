import { createFileRoute } from "@tanstack/react-router";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { LogIn } from "lucide-react";
import { API_URL } from "@/lib/api/api";

type LoginSearchParams = {
  next?: string;
};

export const Route = createFileRoute("/login")({
  component: LoginComponent,
  validateSearch: (search: Record<string, unknown>): LoginSearchParams => ({
    next: typeof search.next === "string" ? search.next : undefined,
  }),
});

function LoginComponent() {
  const { next } = Route.useSearch();
  const loginAction = next
    ? `${API_URL}/login?next=${encodeURIComponent(next)}`
    : `${API_URL}/login`;

  return (
    <main className="flex h-screen items-center justify-center px-4">
      <Card className="w-full max-w-[25rem]">
        <CardHeader>
          <CardTitle>Sign in</CardTitle>
          <CardDescription>
            Only Azure AD is currently supported.
          </CardDescription>
        </CardHeader>
        <CardFooter>
          <form action={loginAction} method="POST" className="w-full">
            <Button className="w-full" type="submit">
              <LogIn className="mr-2 h-4 w-4" />
              Sign in with Azure
            </Button>
          </form>
        </CardFooter>
      </Card>
    </main>
  );
}

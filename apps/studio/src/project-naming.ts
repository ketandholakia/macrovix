/**
 * Default naming for new projects. The broker refuses a second project with an
 * existing name, so the workbench picks the next free one.
 */
export const DEFAULT_PROJECT_NAME = "Untitled Project";
const MAX_ATTEMPTS = 100;

/**
 * Create a project under the first free default name. Names in `takenNames` are
 * skipped; a name the broker reports as existing (for example a directory left
 * on disk) is skipped too. Every other failure propagates unchanged.
 */
export async function createUniquelyNamedProject<T>(
  create: (name: string) => Promise<T>,
  takenNames: Iterable<string>,
): Promise<{ name: string; created: T }> {
  const taken = new Set([...takenNames].map((name) => name.toLowerCase()));
  for (let index = 1; index <= MAX_ATTEMPTS; index += 1) {
    const name = index === 1 ? DEFAULT_PROJECT_NAME : `${DEFAULT_PROJECT_NAME} ${index}`;
    if (taken.has(name.toLowerCase())) continue;
    try {
      return { name, created: await create(name) };
    } catch (error) {
      if (!String(error).includes("already exists")) throw error;
    }
  }
  throw new Error("No free default project name is available.");
}

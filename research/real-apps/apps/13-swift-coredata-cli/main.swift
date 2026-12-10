// 13-swift-coredata-cli: Core Data from Swift with a model built in code (no .xcdatamodeld,
// which needs Xcode's momc): two entities with a to-many relationship, a SQLite store in a
// temp directory, save, fetch with NSPredicate + NSSortDescriptor, count, batch of edits,
// and a reload from a fresh container. Ends with "RESULT PASS" or "RESULT FAIL n".
import CoreData
import Foundation

var failures = 0
func check(_ name: String, _ ok: Bool) {
    print("CHECK \(name) \(ok ? "ok" : "FAIL")")
    if !ok { failures += 1 }
}

func makeModel() -> NSManagedObjectModel {
    let project = NSEntityDescription(); project.name = "Project"; project.managedObjectClassName = "NSManagedObject"
    let task = NSEntityDescription(); task.name = "Task"; task.managedObjectClassName = "NSManagedObject"
    func attr(_ n: String, _ t: NSAttributeType, optional: Bool = false) -> NSAttributeDescription {
        let a = NSAttributeDescription(); a.name = n; a.attributeType = t; a.isOptional = optional; return a
    }
    let tasks = NSRelationshipDescription(); tasks.name = "tasks"; tasks.destinationEntity = task
    tasks.minCount = 0; tasks.maxCount = 0; tasks.deleteRule = .cascadeDeleteRule
    let owner = NSRelationshipDescription(); owner.name = "project"; owner.destinationEntity = project
    owner.minCount = 0; owner.maxCount = 1; owner.isOptional = true
    tasks.inverseRelationship = owner; owner.inverseRelationship = tasks
    project.properties = [attr("name", .stringAttributeType), tasks]
    task.properties = [attr("title", .stringAttributeType), attr("estimate", .integer64AttributeType),
                       attr("done", .booleanAttributeType), attr("created", .dateAttributeType, optional: true), owner]
    let m = NSManagedObjectModel(); m.entities = [project, task]; return m
}

print("13-swift-coredata-cli")
let model = makeModel()
let dir = FileManager.default.temporaryDirectory.appendingPathComponent("realapps-coredata-\(getpid())")
try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
let storeURL = dir.appendingPathComponent("Tasks.sqlite")

func container() -> NSPersistentContainer {
    let c = NSPersistentContainer(name: "Tasks", managedObjectModel: model)
    let d = NSPersistentStoreDescription(url: storeURL); d.type = NSSQLiteStoreType
    c.persistentStoreDescriptions = [d]
    var loadError: Error?
    c.loadPersistentStores { _, e in loadError = e }
    check("load-store", loadError == nil)
    if let e = loadError { print("store error: \(e)") }
    return c
}

do {
    let c1 = container()
    let ctx = c1.viewContext
    let p = NSEntityDescription.insertNewObject(forEntityName: "Project", into: ctx)
    p.setValue("Darling", forKey: "name")
    for (i, t) in ["build corpus", "run CLIs", "run GUIs", "install runtime", "write report"].enumerated() {
        let task = NSEntityDescription.insertNewObject(forEntityName: "Task", into: ctx)
        task.setValue(t, forKey: "title"); task.setValue(Int64(i + 1) * 2, forKey: "estimate")
        task.setValue(i < 2, forKey: "done"); task.setValue(Date(), forKey: "created"); task.setValue(p, forKey: "project")
    }
    try ctx.save()
    check("save", !ctx.hasChanges)
    let req = NSFetchRequest<NSManagedObject>(entityName: "Task")
    req.predicate = NSPredicate(format: "done == NO AND estimate >= %d", 6)
    req.sortDescriptors = [NSSortDescriptor(key: "estimate", ascending: false)]
    let open = try ctx.fetch(req)
    check("fetch-predicate-sort", open.map { $0.value(forKey: "title") as! String } == ["write report", "install runtime", "run GUIs"])
    check("count", try ctx.count(for: NSFetchRequest<NSManagedObject>(entityName: "Task")) == 5)
    open.first?.setValue(true, forKey: "done")
    try ctx.save()
}
do {
    let c2 = container()
    let ctx = c2.viewContext
    let req = NSFetchRequest<NSManagedObject>(entityName: "Project")
    let projects = try ctx.fetch(req)
    let tasks = (projects.first?.value(forKey: "tasks") as? Set<NSManagedObject>) ?? []
    check("reload-relationship", projects.count == 1 && tasks.count == 5)
    check("reload-edits", tasks.filter { $0.value(forKey: "done") as? Bool == true }.count == 3)
    let sum = tasks.compactMap { $0.value(forKey: "estimate") as? Int64 }.reduce(0, +)
    check("aggregate", sum == 30)
} catch {
    check("coredata: \(error)", false)
}
try? FileManager.default.removeItem(at: dir)
print(failures == 0 ? "RESULT PASS" : "RESULT FAIL \(failures)")
exit(failures == 0 ? 0 : 1)

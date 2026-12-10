// TodoApp.m - "Todos", a sample iPhone app written the way typical UIKit apps are written
// (Objective-C, no storyboard), used to check that the macbox UIKit runs a whole app:
//   - UINavigationController with a UITableViewController list (Subtitle cells: title, notes,
//     a priority dot image from the bundle, a checkmark when done), editButtonItem, "+" button;
//   - swipe actions (Delete, Done/Undo) and editing-mode delete;
//   - "+" presents a UINavigationController modally with an Auto Layout + UIStackView form:
//     title and notes UITextFields, priority UISegmentedControl, "Done already" UISwitch, Save
//     enabled only while the title is non-empty, Cancel;
//   - tapping a row pushes a detail screen: Completed UISwitch, a double-tap gesture on the title
//     that toggles completion, and a Delete button that asks with a UIAlertController.
// The app prints its model after every change ("LIST <n>: [x] title (prio) | ...") and the
// window positions of the controls a test needs ("POS <name> <x> <y>", centres in window points).
#import <UIKit/UIKit.h>
#import <objc/runtime.h>
#include <stdio.h>

static void say(NSString *fmt, ...) NS_FORMAT_FUNCTION(1, 2);
static void say(NSString *fmt, ...)
{
	va_list ap; va_start(ap, fmt);
	NSString *s = [[NSString alloc] initWithFormat:fmt arguments:ap];
	va_end(ap);
	printf("%s\n", [s UTF8String]); fflush(stdout);
}

static void pos(UIView *v, NSString *name)
{
	UIWindow *w = [[UIApplication sharedApplication] keyWindow];
	CGRect r = [v convertRect:v.bounds toView:w];
	say(@"POS %@ %.0f %.0f", name, CGRectGetMidX(r), CGRectGetMidY(r));
}

// ---------------------------------------------------------------------------------------------
@interface Todo : NSObject
@property (nonatomic, copy) NSString *title, *notes;
@property (nonatomic) NSInteger priority; // 0 low, 1 medium, 2 high
@property (nonatomic) BOOL done;
@end
@implementation Todo
+ (instancetype)title:(NSString *)t notes:(NSString *)n priority:(NSInteger)p { Todo *x = [Todo new]; x.title = t; x.notes = n; x.priority = p; return x; }
@end

static NSMutableArray<Todo *> *gTodos;
static NSString *const kPriorities[] = {@"Low", @"Medium", @"High"};

static void dumpList(void)
{
	NSMutableArray *parts = [NSMutableArray array];
	for (Todo *t in gTodos) [parts addObject:[NSString stringWithFormat:@"[%@] %@ (%@)", t.done ? @"x" : @" ", t.title, kPriorities[t.priority]]];
	say(@"LIST %lu: %@", (unsigned long)gTodos.count, [parts componentsJoinedByString:@" | "]);
}

// ---------------------------------------------------------------------------------------------
@class AddTodoVC;
@protocol AddTodoDelegate <NSObject>
- (void)addTodo:(AddTodoVC *)vc didSave:(Todo *)todo;
@end

@interface AddTodoVC : UIViewController <UITextFieldDelegate>
@property (nonatomic, weak) id<AddTodoDelegate> delegate;
@property (nonatomic, strong) UITextField *titleField, *notesField;
@property (nonatomic, strong) UISegmentedControl *priority;
@property (nonatomic, strong) UISwitch *doneSwitch;
@end

@implementation AddTodoVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.title = @"New Todo";
	self.view.backgroundColor = [UIColor systemGroupedBackgroundColor];
	self.navigationItem.leftBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemCancel target:self action:@selector(cancel:)];
	self.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemSave target:self action:@selector(save:)];
	self.navigationItem.rightBarButtonItem.enabled = NO;

	self.titleField = [UITextField new];
	self.titleField.placeholder = @"What needs doing?";
	self.titleField.borderStyle = UITextBorderStyleRoundedRect;
	self.titleField.delegate = self;
	self.titleField.returnKeyType = UIReturnKeyNext;
	[self.titleField addTarget:self action:@selector(titleChanged:) forControlEvents:UIControlEventEditingChanged];
	self.notesField = [UITextField new];
	self.notesField.placeholder = @"Notes";
	self.notesField.borderStyle = UITextBorderStyleRoundedRect;
	self.notesField.delegate = self;
	self.priority = [[UISegmentedControl alloc] initWithItems:@[kPriorities[0], kPriorities[1], kPriorities[2]]];
	self.priority.selectedSegmentIndex = 1;
	UILabel *doneLabel = [UILabel new];
	doneLabel.text = @"Done already";
	self.doneSwitch = [UISwitch new];
	UIStackView *doneRow = [[UIStackView alloc] initWithArrangedSubviews:@[doneLabel, self.doneSwitch]];
	doneRow.axis = UILayoutConstraintAxisHorizontal;
	doneRow.alignment = UIStackViewAlignmentCenter;
	UIStackView *form = [[UIStackView alloc] initWithArrangedSubviews:@[self.titleField, self.notesField, self.priority, doneRow]];
	form.axis = UILayoutConstraintAxisVertical;
	form.spacing = 12;
	form.translatesAutoresizingMaskIntoConstraints = NO;
	[self.view addSubview:form];
	[NSLayoutConstraint activateConstraints:@[
		[form.topAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.topAnchor constant:20],
		[form.leadingAnchor constraintEqualToAnchor:self.view.layoutMarginsGuide.leadingAnchor],
		[form.trailingAnchor constraintEqualToAnchor:self.view.layoutMarginsGuide.trailingAnchor],
	]];
}
- (void)viewDidAppear:(BOOL)animated
{
	[super viewDidAppear:animated];
	say(@"SCREEN add");
	[self.titleField becomeFirstResponder];
	pos(self.titleField, @"addTitle"); pos(self.notesField, @"addNotes");
	pos(self.doneSwitch, @"addDone");
	CGRect seg = [self.priority convertRect:self.priority.bounds toView:[[UIApplication sharedApplication] keyWindow]];
	say(@"POS addHigh %.0f %.0f", CGRectGetMinX(seg) + seg.size.width * 5 / 6, CGRectGetMidY(seg));
}
- (void)titleChanged:(UITextField *)f
{
	BOOL ok = [[f.text stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceCharacterSet]] length] > 0;
	if (ok != self.navigationItem.rightBarButtonItem.enabled) say(@"SAVE %@", ok ? @"enabled" : @"disabled");
	self.navigationItem.rightBarButtonItem.enabled = ok;
}
- (BOOL)textFieldShouldReturn:(UITextField *)f
{
	if (f == self.titleField) [self.notesField becomeFirstResponder]; else [f resignFirstResponder];
	return YES;
}
- (void)cancel:(id)s { say(@"ACTION cancel"); [self dismissViewControllerAnimated:YES completion:nil]; }
- (void)save:(id)s
{
	Todo *t = [Todo title:self.titleField.text notes:self.notesField.text priority:self.priority.selectedSegmentIndex];
	t.done = self.doneSwitch.isOn;
	say(@"ACTION save \"%@\"", t.title);
	[self.delegate addTodo:self didSave:t];
	[self dismissViewControllerAnimated:YES completion:^{ say(@"DISMISSED add"); }];
}
@end

// ---------------------------------------------------------------------------------------------
@interface DetailVC : UIViewController
@property (nonatomic, strong) Todo *todo;
@property (nonatomic, strong) UILabel *titleLabel, *meta;
@property (nonatomic, strong) UISwitch *doneSwitch;
@end

@implementation DetailVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.title = @"Details";
	self.view.backgroundColor = [UIColor whiteColor];
	self.titleLabel = [UILabel new];
	self.titleLabel.font = [UIFont boldSystemFontOfSize:28];
	self.titleLabel.numberOfLines = 0;
	self.titleLabel.userInteractionEnabled = YES;
	UITapGestureRecognizer *dbl = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(doubleTapped:)];
	dbl.numberOfTapsRequired = 2;
	[self.titleLabel addGestureRecognizer:dbl];
	UILabel *notes = [UILabel new];
	notes.text = self.todo.notes.length ? self.todo.notes : @"No notes";
	notes.textColor = [UIColor secondaryLabelColor];
	notes.numberOfLines = 0;
	self.meta = [UILabel new];
	UILabel *doneLabel = [UILabel new];
	doneLabel.text = @"Completed";
	self.doneSwitch = [UISwitch new];
	[self.doneSwitch addTarget:self action:@selector(toggled:) forControlEvents:UIControlEventValueChanged];
	UIStackView *doneRow = [[UIStackView alloc] initWithArrangedSubviews:@[doneLabel, self.doneSwitch]];
	doneRow.alignment = UIStackViewAlignmentCenter;
	UIButton *del = [UIButton buttonWithType:UIButtonTypeSystem];
	[del setTitle:@"Delete Todo" forState:UIControlStateNormal];
	[del setTitleColor:[UIColor systemRedColor] forState:UIControlStateNormal];
	del.backgroundColor = [UIColor colorWithWhite:0.95 alpha:1];
	[del addTarget:self action:@selector(deleteTapped:) forControlEvents:UIControlEventTouchUpInside];
	[del.heightAnchor constraintEqualToConstant:44].active = YES;
	UIStackView *stack = [[UIStackView alloc] initWithArrangedSubviews:@[self.titleLabel, notes, self.meta, doneRow, del]];
	stack.axis = UILayoutConstraintAxisVertical;
	stack.spacing = 16;
	stack.translatesAutoresizingMaskIntoConstraints = NO;
	[self.view addSubview:stack];
	[NSLayoutConstraint activateConstraints:@[
		[stack.topAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.topAnchor constant:24],
		[stack.leadingAnchor constraintEqualToAnchor:self.view.layoutMarginsGuide.leadingAnchor],
		[stack.trailingAnchor constraintEqualToAnchor:self.view.layoutMarginsGuide.trailingAnchor],
	]];
	self.navigationItem.largeTitleDisplayMode = UINavigationItemLargeTitleDisplayModeNever;
	objc_setAssociatedObject(self, "del", del, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	[self refresh];
}
- (void)refresh
{
	self.titleLabel.text = self.todo.title;
	self.meta.text = [NSString stringWithFormat:@"Priority: %@", kPriorities[self.todo.priority]];
	self.doneSwitch.on = self.todo.done;
}
- (void)viewDidAppear:(BOOL)animated
{
	[super viewDidAppear:animated];
	say(@"SCREEN detail \"%@\" done=%d", self.todo.title, self.todo.done);
	pos(self.doneSwitch, @"detailDone"); pos(self.titleLabel, @"detailTitle");
	pos(objc_getAssociatedObject(self, "del"), @"detailDelete");
}
- (void)toggled:(UISwitch *)s { self.todo.done = s.isOn; say(@"ACTION completed %d", s.isOn); dumpList(); }
- (void)doubleTapped:(UITapGestureRecognizer *)g { self.todo.done = !self.todo.done; [self refresh]; say(@"ACTION double-tap completed %d", self.todo.done); dumpList(); }
- (void)deleteTapped:(id)s
{
	UIAlertController *a = [UIAlertController alertControllerWithTitle:@"Delete this todo?" message:self.todo.title preferredStyle:UIAlertControllerStyleAlert];
	[a addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel handler:^(UIAlertAction *x) { say(@"ACTION delete cancelled"); }]];
	[a addAction:[UIAlertAction actionWithTitle:@"Delete" style:UIAlertActionStyleDestructive handler:^(UIAlertAction *x) {
		[gTodos removeObject:self.todo];
		say(@"ACTION deleted \"%@\"", self.todo.title);
		dumpList();
		[self.navigationController popViewControllerAnimated:YES];
	}]];
	[self presentViewController:a animated:YES completion:^{ say(@"SCREEN alert"); }];
}
@end

// ---------------------------------------------------------------------------------------------
@interface ListVC : UITableViewController <AddTodoDelegate>
@end

@implementation ListVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.title = @"Todos";
	self.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemAdd target:self action:@selector(add:)];
	self.navigationItem.leftBarButtonItem = self.editButtonItem;
	self.tableView.rowHeight = 60;
	[self.tableView registerClass:[UITableViewCell class] forCellReuseIdentifier:@"plain"];
}
- (void)viewWillAppear:(BOOL)animated
{
	[super viewWillAppear:animated];
	[self.tableView reloadData];
}
- (void)viewDidAppear:(BOOL)animated { [super viewDidAppear:animated]; say(@"SCREEN list"); dumpList(); }
- (NSInteger)tableView:(UITableView *)tv numberOfRowsInSection:(NSInteger)s { return gTodos.count; }
- (UITableViewCell *)tableView:(UITableView *)tv cellForRowAtIndexPath:(NSIndexPath *)ip
{
	UITableViewCell *c = [tv dequeueReusableCellWithIdentifier:@"todo"];
	if (!c) c = [[UITableViewCell alloc] initWithStyle:UITableViewCellStyleSubtitle reuseIdentifier:@"todo"];
	Todo *t = gTodos[ip.row];
	c.textLabel.text = t.title;
	c.textLabel.textColor = t.done ? [UIColor secondaryLabelColor] : [UIColor labelColor];
	c.detailTextLabel.text = t.notes.length ? t.notes : kPriorities[t.priority];
	c.imageView.image = [UIImage imageNamed:t.priority == 2 ? @"dot-high" : (t.priority == 1 ? @"dot-medium" : @"dot-low")];
	c.accessoryType = t.done ? UITableViewCellAccessoryCheckmark : UITableViewCellAccessoryDisclosureIndicator;
	return c;
}
- (void)tableView:(UITableView *)tv didSelectRowAtIndexPath:(NSIndexPath *)ip
{
	DetailVC *d = [DetailVC new];
	d.todo = gTodos[ip.row];
	say(@"ACTION open \"%@\"", d.todo.title);
	[self.navigationController pushViewController:d animated:YES];
}
- (void)tableView:(UITableView *)tv commitEditingStyle:(UITableViewCellEditingStyle)style forRowAtIndexPath:(NSIndexPath *)ip
{
	if (style != UITableViewCellEditingStyleDelete) return;
	say(@"ACTION deleted \"%@\"", gTodos[ip.row].title);
	[gTodos removeObjectAtIndex:ip.row];
	[tv deleteRowsAtIndexPaths:@[ip] withRowAnimation:UITableViewRowAnimationAutomatic];
	dumpList();
}
- (UISwipeActionsConfiguration *)tableView:(UITableView *)tv trailingSwipeActionsConfigurationForRowAtIndexPath:(NSIndexPath *)ip
{
	if (tv.isEditing) return nil;
	Todo *t = gTodos[ip.row];
	UIContextualAction *del = [UIContextualAction contextualActionWithStyle:UIContextualActionStyleDestructive title:@"Delete" handler:^(UIContextualAction *a, UIView *v, void (^done)(BOOL)) {
		say(@"ACTION swipe-deleted \"%@\"", t.title);
		NSUInteger i = [gTodos indexOfObject:t];
		[gTodos removeObjectAtIndex:i];
		[tv deleteRowsAtIndexPaths:@[[NSIndexPath indexPathForRow:i inSection:0]] withRowAnimation:UITableViewRowAnimationAutomatic];
		dumpList();
		done(YES);
	}];
	UIContextualAction *toggle = [UIContextualAction contextualActionWithStyle:UIContextualActionStyleNormal title:t.done ? @"Undo" : @"Done" handler:^(UIContextualAction *a, UIView *v, void (^done)(BOOL)) {
		t.done = !t.done;
		say(@"ACTION swipe-toggled \"%@\" done=%d", t.title, t.done);
		[tv reloadRowsAtIndexPaths:@[ip] withRowAnimation:UITableViewRowAnimationNone];
		dumpList();
		done(YES);
	}];
	toggle.backgroundColor = [UIColor systemGreenColor];
	return [UISwipeActionsConfiguration configurationWithActions:@[del, toggle]];
}
- (void)add:(id)s
{
	AddTodoVC *a = [AddTodoVC new];
	a.delegate = self;
	UINavigationController *nav = [[UINavigationController alloc] initWithRootViewController:a];
	say(@"ACTION add");
	[self presentViewController:nav animated:YES completion:nil];
}
- (void)addTodo:(AddTodoVC *)vc didSave:(Todo *)todo
{
	[gTodos insertObject:todo atIndex:0];
	[self.tableView insertRowsAtIndexPaths:@[[NSIndexPath indexPathForRow:0 inSection:0]] withRowAnimation:UITableViewRowAnimationAutomatic];
	dumpList();
}
- (void)setEditing:(BOOL)e animated:(BOOL)a { [super setEditing:e animated:a]; say(@"ACTION editing %d", e); }
@end

// ---------------------------------------------------------------------------------------------
@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	gTodos = [NSMutableArray arrayWithArray:@[
		[Todo title:@"Buy milk" notes:@"Oat, 2 cartons" priority:1],
		[Todo title:@"Call mom" notes:@"" priority:2],
		[Todo title:@"Book dentist" notes:@"Before Friday" priority:0],
	]];
	self.window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
	self.window.rootViewController = [[UINavigationController alloc] initWithRootViewController:[[ListVC alloc] initWithStyle:UITableViewStylePlain]];
	[self.window makeKeyAndVisible];
	return YES;
}
@end

int main(int argc, char *argv[])
{
	@autoreleasepool { return UIApplicationMain(argc, argv, nil, NSStringFromClass([AppDelegate class])); }
}

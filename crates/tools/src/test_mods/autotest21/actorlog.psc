Scriptname VrmAt21ActorLog extends Actor
; Logs what happens to the actor it is attached to (every actor of a base
; carrying it), each event with the real time in hundredths.
String Log = ""
Int Marker = 7

Function Add(String s)
    Log = Log + s + "@" + Math.Floor(Utility.GetCurrentRealTime() * 100.0) + " "
EndFunction

String Function Take()
    String s = Log
    Log = ""
    return s
EndFunction

; Added for autotest29: blows counted as they land, and the blow at which
; a watched disease first shows (HasSpell, HasMagicEffect, max stamina
; below a mark). A hit whose source is a spell is counted apart.
Int Blows = 0
Int SpellHits = 0
Int LastSpellSource = 0
Spell WatchSpell
MagicEffect WatchEffect
Float WatchStamina = 0.0
Int SpellBlow = -1
Int EffectBlow = -1
Int StaminaBlow = -1

Function Watch(Spell s, MagicEffect e, Float staminaMark)
    Blows = 0
    SpellHits = 0
    LastSpellSource = 0
    SpellBlow = -1
    EffectBlow = -1
    StaminaBlow = -1
    WatchSpell = s
    WatchEffect = e
    WatchStamina = staminaMark
EndFunction

; Checks the watched disease after a hit; the blow so far is the one.
Function CheckWatch()
    If WatchStamina <= 0.0
        return
    EndIf
    If SpellBlow < 0 && HasSpell(WatchSpell)
        SpellBlow = Blows
    EndIf
    If EffectBlow < 0 && HasMagicEffect(WatchEffect)
        EffectBlow = Blows
    EndIf
    If StaminaBlow < 0 && GetActorValueMax("Stamina") < WatchStamina
        StaminaBlow = Blows
    EndIf
EndFunction

; Added for autotest30: the spells cast (potions too) and bleedouts alone,
; each with the seconds since MarkCasts, apart from the full log.
String Casts = ""
Float CastsFrom = 0.0

Function MarkCasts()
    Casts = ""
    CastsFrom = Utility.GetCurrentRealTime()
EndFunction

; Added for autotest33: each cast also gives the health fraction it began at
; ("@t/h"), after MarkCastsWithHealth.
Bool CastHealth = false

Function MarkCastsWithHealth()
    MarkCasts()
    CastHealth = true
EndFunction

Function AddCast(String s)
    ; Added for autotest34: at most CastLimit kept, if set, the rest counted.
    If CastLimit > 0 && CastsKept >= CastLimit
        CastsOver += 1
        return
    EndIf
    CastsKept += 1
    String at = "@" + (Math.Floor((Utility.GetCurrentRealTime() - CastsFrom) * 10.0) / 10.0)
    If CastHealth
        at += "/" + (Math.Floor(GetActorValuePercentage("Health") * 1000.0) / 1000.0)
    EndIf
    Casts = Casts + s + at + " "
EndFunction

String Function TakeCasts()
    String s = Casts
    Casts = ""
    ; Added for autotest34.
    If CastsOver > 0
        s += "+" + CastsOver + " more "
    EndIf
    CastsOver = 0
    CastsKept = 0
    return s
EndFunction

; Added for autotest34: AddCast keeps at most n (0: all).
Int CastLimit = 0
Int CastsKept = 0
Int CastsOver = 0

Function LimitCasts(Int n)
    CastLimit = n
    CastsKept = 0
    CastsOver = 0
EndFunction

; Added for autotest32: when chosen things happen, each kept as a count, the
; gaps between one and the next (mean, least, most, the first six) and the
; first's time, from MarkTimes. 0: blows taken (OnHit, not by a spell); 1:
; of those, power attacks; 2-5: the animation events weaponSwing,
; preHitFrame, HitFrame and attackStop, once WatchSwings registers them;
; 6, 7 (test-mod pens25): weapons equipped and unequipped.
Bool TimesOn = false
Float TimesFrom = 0.0
Int[] TimeCount
Float[] TimeFirst
Float[] TimeLast
Float[] GapSum
Float[] GapMin
Float[] GapMax
String[] GapList

Function MarkTimes()
    TimeCount = new Int[8]
    TimeFirst = new Float[8]
    TimeLast = new Float[8]
    GapSum = new Float[8]
    GapMin = new Float[8]
    GapMax = new Float[8]
    GapList = new String[8]
    Int k = 0
    While k < 8
        GapMin[k] = 1000.0
        GapList[k] = ""
        k += 1
    EndWhile
    TimesFrom = Utility.GetCurrentRealTime()
    TimesOn = true
EndFunction

; Added for test-mod pens25: at its next weaponSwing (WatchSwings first),
; Disarming is cast at it by DisarmBy (once), and the times from MarkTimes
; of the cast, the first weapon unequipped after it, and the first weapon
; equipped after the cast, with which, are kept (the latter not waiting on
; the unequip, in case a disarm sends none). autotest33 adds other ways to
; take the weapon (ActOnSwing's modes); the times are kept the same way,
; "the cast" being the action.
Spell Disarming
Actor DisarmBy
Float DisarmCastAt = -1.0
Float DisarmLostAt = -1.0
Float DisarmArmedAt = -1.0
Form DisarmArmedWith
; 0: cast Disarming; 1: UnequipItem(ActWeapon); 2: RemoveItem(ActWeapon);
; 3: cast Disarming (a stagger), then 0.1 s on RemoveItem(ActWeapon); 4:
; at the next HitFrame, 0.5 s on, RemoveItem(ActWeapon) (between swings).
; Added for autotest34 (with WatchHold's poll): 5: cast Disarming, then
; RemoveItem(ActWeapon) once a stagger shows; 6: cast Disarming, then
; RemoveItem(ActWeapon) once the stagger has ended; 7: at the next
; HitFrame, 0.5 s on, cast Disarming (between swings); 8: set the graph's
; bNoStagger, then cast Disarming.
Int ActMode = -1
Form ActWeapon

Function DisarmOnSwing(Spell s, Actor by)
    ActOnSwing(0, s, by, None)
EndFunction

Function ActOnSwing(Int mode, Spell s, Actor by, Form weapon)
    Disarming = s
    DisarmBy = by
    ActMode = mode
    ActWeapon = weapon
    DisarmCastAt = -1.0
    DisarmLostAt = -1.0
    DisarmArmedAt = -1.0
    DisarmArmedWith = None
EndFunction

; Takes the action ActOnSwing armed, once.
Function Act()
    Int mode = ActMode
    ActMode = -1
    DisarmCastAt = SinceMark()
    ; Added for autotest34: the poll first, then the action.
    If mode == 5
        RemoveWhen = 1
    ElseIf mode == 6
        RemoveWhen = 2
    EndIf
    If HoldFor > 0.0
        RegisterForSingleUpdate(0.01)
    EndIf
    If mode == 8
        SetAnimationVariableBool("bNoStagger", true)
        NoStaggerSet = GetAnimationVariableBool("bNoStagger")
    EndIf
    If mode == 0 || mode == 3 || mode >= 5
        Disarming.Cast(DisarmBy, self)
    EndIf
    If mode == 1
        UnequipItem(ActWeapon, false, true)
    ElseIf mode == 2
        RemoveItem(ActWeapon, 1, true)
    ElseIf mode == 3
        Utility.Wait(0.1)
        RemoveItem(ActWeapon, 1, true)
    EndIf
EndFunction

; "cast at c, lost at l, armed at a with #id" (-1: not yet).
String Function Disarmed()
    String s = "cast at " + (Math.Floor(DisarmCastAt * 100.0) / 100.0) + ", lost at " + (Math.Floor(DisarmLostAt * 100.0) / 100.0) + ", armed at " + (Math.Floor(DisarmArmedAt * 100.0) / 100.0)
    If DisarmArmedWith != None
        s += " with #" + DisarmArmedWith.GetFormID()
    EndIf
    return s
EndFunction

Float Function DisarmCast()
    return DisarmCastAt
EndFunction

Float Function DisarmLost()
    return DisarmLostAt
EndFunction

Float Function DisarmArmed()
    return DisarmArmedAt
EndFunction

Float Function SinceMark()
    return Utility.GetCurrentRealTime() - TimesFrom
EndFunction

Function WatchSwings()
    RegisterForAnimationEvent(self, "weaponSwing")
    RegisterForAnimationEvent(self, "preHitFrame")
    RegisterForAnimationEvent(self, "HitFrame")
    RegisterForAnimationEvent(self, "attackStop")
EndFunction

; Added for autotest33: the gaps between blows taken (thing 0) by size,
; in s: below 1.0, 1.0 to 1.15, 1.15 to 1.5, 1.5 to 2, 2 to 3, 3 to 5, 5 on.
Int[] BlowGaps

Function BinBlowGap(Float gap)
    If BlowGaps == None
        BlowGaps = new Int[7]
    EndIf
    Int b = 6
    If gap < 1.0
        b = 0
    ElseIf gap < 1.15
        b = 1
    ElseIf gap < 1.5
        b = 2
    ElseIf gap < 2.0
        b = 3
    ElseIf gap < 3.0
        b = 4
    ElseIf gap < 5.0
        b = 5
    EndIf
    BlowGaps[b] = BlowGaps[b] + 1
EndFunction

; The blows' gaps by size, "a/b/c/d/e/f/g" (see BlowGaps).
String Function BlowGapBins()
    If BlowGaps == None
        return "0/0/0/0/0/0/0"
    EndIf
    return BlowGaps[0] + "/" + BlowGaps[1] + "/" + BlowGaps[2] + "/" + BlowGaps[3] + "/" + BlowGaps[4] + "/" + BlowGaps[5] + "/" + BlowGaps[6]
EndFunction

Function Stamp(Int k)
    If !TimesOn
        return
    EndIf
    Float t = Utility.GetCurrentRealTime() - TimesFrom
    If TimeCount[k] == 0
        TimeFirst[k] = t
    Else
        Float gap = t - TimeLast[k]
        If k == 0
            BinBlowGap(gap)
        EndIf
        GapSum[k] = GapSum[k] + gap
        If gap < GapMin[k]
            GapMin[k] = gap
        EndIf
        If gap > GapMax[k]
            GapMax[k] = gap
        EndIf
        If TimeCount[k] <= 6
            GapList[k] = GapList[k] + " " + (Math.Floor(gap * 100.0) / 100.0)
        EndIf
    EndIf
    TimeLast[k] = t
    TimeCount[k] = TimeCount[k] + 1
EndFunction

; Thing k as "n" or "n, first at t, gaps mean m, least to most; first: ...".
String Function Times(Int k)
    If !TimesOn
        return "-"
    EndIf
    Int n = TimeCount[k]
    String s = "" + n
    If n > 0
        s += " from " + (Math.Floor(TimeFirst[k] * 100.0) / 100.0)
    EndIf
    If n > 1
        s += ", gaps " + (Math.Floor(GapSum[k] / (n - 1) * 100.0) / 100.0) + " (" + (Math.Floor(GapMin[k] * 100.0) / 100.0) + " to " + (Math.Floor(GapMax[k] * 100.0) / 100.0) + "):" + GapList[k]
    EndIf
    return s
EndFunction

String Function Counts()
    return Blows + " blows, " + SpellHits + " spell hits (last #" + LastSpellSource + "); first at blow: HasSpell " + SpellBlow + ", HasMagicEffect " + EffectBlow + ", max stamina down " + StaminaBlow
EndFunction

Event OnHit(ObjectReference akAggressor, Form akSource, Projectile akProjectile, Bool abPowerAttack, Bool abSneakAttack, Bool abBashAttack, Bool abHitBlocked)
    String s = "hit"
    If abPowerAttack
        s += "+power"
    EndIf
    If abSneakAttack
        s += "+sneak"
    EndIf
    If abBashAttack
        s += "+bash"
    EndIf
    If abHitBlocked
        s += "+blocked"
    EndIf
    ; Added for test-mod explosions: the source's and aggressor's ids.
    If akSource != None
        s += "#" + akSource.GetFormID()
    EndIf
    If akAggressor != None
        s += "<" + akAggressor.GetFormID()
    EndIf
    Add(s)
    Spell sp = akSource as Spell
    If sp != None
        SpellHits += 1
        LastSpellSource = sp.GetFormID()
    Else
        Blows += 1
        Stamp(0)
        If abPowerAttack
            Stamp(1)
        EndIf
    EndIf
    CheckWatch()
EndEvent

; Added for autotest35: each combat state change after MarkTrail, with
; whom it is against (E, X, D as MarkTrail names them, or the form id) and
; the seconds from the mark.
Bool TrailOn = false
Float TrailFrom = 0.0
String Trail = ""
Actor TrailE
Actor TrailX
Actor TrailD

Function MarkTrail(Actor e, Actor x, Actor d)
    TrailE = e
    TrailX = x
    TrailD = d
    Trail = ""
    TrailFrom = Utility.GetCurrentRealTime()
    TrailOn = true
EndFunction

String Function TrailWho(Actor a)
    If a == None
        return "none"
    ElseIf a == TrailE
        return "E"
    ElseIf a == TrailX
        return "X"
    ElseIf a == TrailD
        return "D"
    EndIf
    return IdOf(a)
EndFunction

String Function TrailLine()
    return Trail
EndFunction

Event OnCombatStateChanged(Actor akTarget, Int aeCombatState)
    Add("combat" + aeCombatState)
    If TrailOn
        Trail += aeCombatState + "/" + TrailWho(akTarget) + "@" + Dec2(Utility.GetCurrentRealTime() - TrailFrom) + " "
    EndIf
EndEvent

Event OnEnterBleedout()
    Add("bleedout")
    AddCast("bleedout")
EndEvent

Event OnDying(Actor akKiller)
    Add("dying")
EndEvent

Event OnDeath(Actor akKiller)
    Add("death")
EndEvent

Event OnSpellCast(Form akSpell)
    If akSpell != None
        Add("cast#" + akSpell.GetFormID())
        AddCast("cast#" + akSpell.GetFormID())
    Else
        Add("cast")
        AddCast("cast")
    EndIf
EndEvent

Event OnMagicEffectApply(ObjectReference akCaster, MagicEffect akEffect)
    Add("effect")
EndEvent

Event OnPackageStart(Package akNewPackage)
    Add("pkgstart")
EndEvent

Event OnPackageEnd(Package akOldPackage)
    Add("pkgend")
EndEvent

Event OnPackageChange(Package akOldPackage)
    Add("pkgchange")
EndEvent

Event OnObjectEquipped(Form akBaseObject, ObjectReference akReference)
    Add("equip")
    If akBaseObject as Weapon
        Stamp(6)
        If DisarmCastAt >= 0.0 && DisarmArmedAt < 0.0
            DisarmArmedAt = SinceMark()
            DisarmArmedWith = akBaseObject
            HoldNote("armed", "#" + akBaseObject.GetFormID())
        EndIf
    EndIf
EndEvent

Event OnObjectUnequipped(Form akBaseObject, ObjectReference akReference)
    Add("unequip")
    If akBaseObject as Weapon
        Stamp(7)
        If DisarmCastAt >= 0.0 && DisarmLostAt < 0.0
            DisarmLostAt = SinceMark()
            HoldNote("lost", "")
        EndIf
    EndIf
EndEvent

Event OnSit(ObjectReference akFurniture)
    Add("sit")
EndEvent

Event OnGetUp(ObjectReference akFurniture)
    Add("getup")
EndEvent

Event OnAnimationEvent(ObjectReference akSource, String asEventName)
    Add(asEventName)
    If asEventName == "weaponSwing"
        Stamp(2)
        ; Added for autotest34: the first swing after the loss.
        If HoldOn && DisarmLostAt >= 0.0 && !SwungAfter
            SwungAfter = true
            HoldNote("swing", "")
        EndIf
        If (ActMode >= 0 && ActMode <= 3) || ActMode == 5 || ActMode == 6 || ActMode == 8
            Act()
        EndIf
    ElseIf asEventName == "preHitFrame"
        Stamp(3)
    ElseIf asEventName == "HitFrame"
        Stamp(4)
        ; Added for autotest34: the first HitFrame after the loss.
        If HoldOn && DisarmLostAt >= 0.0 && !HitAfter
            HitAfter = true
            HoldNote("hitframe", "")
        EndIf
        If ActMode == 4
            ActMode = -1
            Utility.Wait(0.5)
            DisarmCastAt = SinceMark()
            RemoveItem(ActWeapon, 1, true)
        ElseIf ActMode == 7
            ; Added for autotest34.
            ActMode = -1
            Utility.Wait(0.5)
            ActMode = 7
            Act()
        EndIf
    ElseIf asEventName == "attackStop"
        Stamp(5)
    ; Added for autotest34: the stagger's and recoil's events, after the act.
    ElseIf HoldOn && DisarmCastAt >= 0.0
        If asEventName == "staggerStop"
            HoldNote("stop", "")
            If RemoveWhen == 2
                TakeNow(4)
            EndIf
        ElseIf asEventName == "staggerStart"
            HoldNote("start", "")
            If RemoveWhen == 1
                TakeNow(5)
            EndIf
        Else
            HoldNote(asEventName, "")
        EndIf
    EndIf
EndEvent

Event OnLoad()
    Add("load")
EndEvent

Event OnUnload()
    Add("unload")
EndEvent

Event OnWardHit(ObjectReference akCaster, Spell akSpell, Int aiStatus)
    Add("ward" + aiStatus)
EndEvent

Event OnLocationChange(Location akOldLoc, Location akNewLoc)
    Add("location")
EndEvent

; Added for autotest34: what follows the action (ActOnSwing), timed by this
; actor's own poll and events, after WatchHold(seconds) (before
; ActOnSwing): its graph's IsStaggering and bEquipOK, read in turn with
; Utility.Wait(0.02) between, from the action for that long, and the
; events staggerStart, staggerStop, recoilStart, recoilLargeStart and
; recoilStop. Kept as a timeline, each entry with its s from the action:
; "stag+" a stagger seen (with the graph's staggerMagnitude then), "stag-"
; its end, "ok-" / "ok+" bEquipOK turning false / true (the first four),
; "take" our RemoveItem (1: once the stagger showed, 2: once it ended, 3:
; none seen in time, 4: at staggerStop, 5: at staggerStart), "lost" and
; "armed" the first weapon unequipped and equipped after the action,
; "swing" and "hitframe" the first weaponSwing and HitFrame after the loss.
Float HoldFor = 0.0
Bool HoldOn = false
String HoldLog = ""
Int RemoveWhen = 0
Bool SwungAfter = false
Bool HitAfter = false
Bool NoStaggerSet = false
Int OkNotes = 0
Int HoldPolls = 0
Float HoldPollFrom = 0.0
Float HoldPollTo = 0.0
Float StagOnAt = -1.0
Float StagOffAt = -1.0

Function WatchHold(Float seconds)
    HoldFor = seconds
    HoldOn = true
    HoldLog = ""
    RemoveWhen = 0
    SwungAfter = false
    HitAfter = false
    NoStaggerSet = false
    OkNotes = 0
    HoldPolls = 0
    StagOnAt = -1.0
    StagOffAt = -1.0
    RegisterForAnimationEvent(self, "staggerStart")
    RegisterForAnimationEvent(self, "staggerStop")
    RegisterForAnimationEvent(self, "recoilStart")
    RegisterForAnimationEvent(self, "recoilLargeStart")
    RegisterForAnimationEvent(self, "recoilStop")
EndFunction

; f to two decimals.
String Function Dec2(Float f)
    String r = ""
    If f < 0.0
        r = "-"
        f = -f
    EndIf
    Int t = Math.Floor(f * 100.0 + 0.5)
    Int frac = t % 100
    r = r + (t / 100) + "."
    If frac < 10
        r += "0"
    EndIf
    return r + frac
EndFunction

; f to three decimals.
String Function Dec3(Float f)
    Int t = Math.Floor(f * 1000.0 + 0.5)
    Int frac = t % 1000
    String r = "" + (t / 1000) + "."
    If frac < 100
        r += "0"
    EndIf
    If frac < 10
        r += "0"
    EndIf
    return r + frac
EndFunction

Function HoldNote(String what, String more)
    HoldLog = HoldLog + what + " " + Dec2(SinceMark() - DisarmCastAt) + more + "; "
EndFunction

Function TakeNow(Int why)
    If RemoveWhen == 0
        return
    EndIf
    RemoveWhen = 0
    HoldNote("take", "(" + why + ")")
    RemoveItem(ActWeapon, 1, true)
EndFunction

Function PollHold()
    Bool was = false
    Bool wasOk = true
    HoldPollFrom = SinceMark()
    Float t = HoldPollFrom
    While t - DisarmCastAt < HoldFor
        Bool st = GetAnimationVariableBool("IsStaggering")
        Bool ok = GetAnimationVariableBool("bEquipOK")
        t = SinceMark()
        HoldPolls += 1
        If st && !was
            HoldNote("stag+", "(m" + Dec2(GetAnimationVariableFloat("staggerMagnitude")) + ")")
            If StagOnAt < 0.0
                StagOnAt = t
            EndIf
            If RemoveWhen == 1
                TakeNow(1)
            EndIf
        ElseIf !st && was
            HoldNote("stag-", "")
            If StagOffAt < 0.0
                StagOffAt = t
            EndIf
            If RemoveWhen == 2
                TakeNow(2)
            EndIf
        EndIf
        was = st
        If ok != wasOk && OkNotes < 4
            OkNotes += 1
            If ok
                HoldNote("ok+", "")
            Else
                HoldNote("ok-", "")
            EndIf
        EndIf
        wasOk = ok
        If RemoveWhen == 1 && t - DisarmCastAt > 1.0
            TakeNow(3)
        ElseIf RemoveWhen == 2 && t - DisarmCastAt > 4.0
            TakeNow(3)
        EndIf
        Utility.Wait(0.02)
    EndWhile
    HoldPollTo = t
EndFunction

; The timeline, with the poll's mean period and, after mode 8, whether
; bNoStagger read back true.
String Function HoldLine()
    String s = HoldLog
    If HoldPolls > 1
        s += "poll " + Dec3((HoldPollTo - HoldPollFrom) / (HoldPolls - 1))
    Else
        s += "polls " + HoldPolls
    EndIf
    If NoStaggerSet
        s += ", bNoStagger read true"
    EndIf
    return s
EndFunction

; The first stagger seen, from the action (-1: none).
Float Function StaggerOn()
    If StagOnAt < 0.0
        return -1.0
    EndIf
    return StagOnAt - DisarmCastAt
EndFunction

Float Function StaggerOff()
    If StagOffAt < 0.0
        return -1.0
    EndIf
    return StagOffAt - DisarmCastAt
EndFunction

Form Function DisarmArmedForm()
    return DisarmArmedWith
EndFunction

; Added for autotest34: casting watched by this actor's own poll after
; WatchCasting(seconds): its graph's IsCastingLeft, then IsCastingRight,
; each turn with Utility.Wait(0.02) between. Each start and stop is kept
; with its s from MarkCasts and the health fraction then ("L+@t/h" and
; "L-@t/h", L or R the hand, a start with the hand's equipped spell), the
; first eight.
Float CastWatchFor = 0.0
String CastingLog = ""
Int CastingNotes = 0
Int CastingOver = 0
Int CastPolls = 0
Float CastPollFrom = 0.0
Float CastPollTo = 0.0

Function WatchCasting(Float seconds)
    CastWatchFor = seconds
    CastingLog = ""
    CastingNotes = 0
    CastingOver = 0
    CastPolls = 0
    RegisterForSingleUpdate(0.01)
EndFunction

Function CastingNote(String what)
    If CastingNotes >= 8
        CastingOver += 1
        return
    EndIf
    CastingNotes += 1
    Float now = Utility.GetCurrentRealTime()
    CastingLog = CastingLog + what + "@" + Dec2(now - CastsFrom) + "/" + Dec3(GetActorValuePercentage("Health")) + " "
EndFunction

Function PollCasting()
    Bool wasL = false
    Bool wasR = false
    CastPollFrom = Utility.GetCurrentRealTime()
    Float t = CastPollFrom
    While t - CastPollFrom < CastWatchFor
        Bool l = GetAnimationVariableBool("IsCastingLeft")
        Bool r = GetAnimationVariableBool("IsCastingRight")
        t = Utility.GetCurrentRealTime()
        CastPolls += 1
        If l && !wasL
            CastingNote("L+" + IdOf(GetEquippedSpell(0)))
        ElseIf !l && wasL
            CastingNote("L-")
        EndIf
        If r && !wasR
            CastingNote("R+" + IdOf(GetEquippedSpell(1)))
        ElseIf !r && wasR
            CastingNote("R-")
        EndIf
        wasL = l
        wasR = r
        Utility.Wait(0.02)
    EndWhile
    CastPollTo = t
EndFunction

String Function IdOf(Form f)
    If f == None
        return ""
    EndIf
    return "#" + f.GetFormID()
EndFunction

; The casting kept, with the poll's mean period.
String Function CastingLine()
    String s = CastingLog
    If CastingOver > 0
        s += "+" + CastingOver + " more "
    EndIf
    If CastPolls > 1
        s += "(poll " + Dec3((CastPollTo - CastPollFrom) / (CastPolls - 1)) + ")"
    Else
        s += "(polls " + CastPolls + ")"
    EndIf
    return s
EndFunction

Event OnUpdate()
    If HoldFor > 0.0 && HoldOn && HoldPolls == 0
        PollHold()
    ElseIf CastWatchFor > 0.0 && CastPolls == 0
        PollCasting()
    EndIf
EndEvent

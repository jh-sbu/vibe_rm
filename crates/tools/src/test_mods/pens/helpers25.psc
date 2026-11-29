; The 5 × 5 test pens' helpers (`pens.rs`, `Batch { pens: Pens::Five }`):
; the pens' markers by number (the form list Pens25, row-major from the
; south-west, pen 12 in the middle under the booth), placing in a pen, the
; player to the booth, objects placed and swept up in the pens.

Int Function PenCount()
    return 25
EndFunction

; Pen i's marker.
ObjectReference Function Pen(Int i)
    return Pens25.GetAt(i) as ObjectReference
EndFunction

; An actor of base b placed in pen i, x / y from its centre.
Actor Function SpawnPen(ActorBase b, Int i, Float x, Float y)
    Actor a = Pen(i).PlaceActorAtMe(b, 4, None)
    a.MoveTo(Pen(i), x, y, 0.0, false)
    return a
EndFunction

Function GoPens()
    Player.MoveTo(Pen25Booth, 0.0, 0.0, 10.0, true)
    Utility.Wait(4.0)
EndFunction

; An object of base f placed in pen i, x / y / z from its centre.
ObjectReference Function PutPen(Form f, Int i, Float x, Float y, Float z)
    ObjectReference o = Pen(i).PlaceAtMe(f, 1, false, false)
    o.MoveTo(Pen(i), x, y, z, false)
    return o
EndFunction

; Deletes every reference of base f lying in the pens.
Function SweepPens(Form f)
    Int i = 0
    While i < 25
        ObjectReference w = Game.FindClosestReferenceOfTypeFromRef(f, Pen(i), 700.0)
        Int n = 0
        While w != None && n < 10
            Gone(w)
            Utility.Wait(0.1)
            w = Game.FindClosestReferenceOfTypeFromRef(f, Pen(i), 700.0)
            If w != None && w.IsDeleted()
                w = None
            EndIf
            n += 1
        EndWhile
        i += 1
    EndWhile
EndFunction

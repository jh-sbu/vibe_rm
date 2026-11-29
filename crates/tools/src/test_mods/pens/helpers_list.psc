; The list batteries' helpers (`pens.rs`, `Batch { pens: Pens::Five }` or
; `Pens::Cube`): the pens' markers by number (the form list PenList:
; row-major from the south-west, layer by layer from the bottom in the
; cube), placing in a pen, the player to the booth, objects placed and
; swept up in the pens.

; Pen i's marker.
ObjectReference Function Pen(Int i)
    return PenList.GetAt(i) as ObjectReference
EndFunction

; An actor of base b placed in pen i, x / y from its centre.
Actor Function SpawnPen(ActorBase b, Int i, Float x, Float y)
    Actor a = Pen(i).PlaceActorAtMe(b, 4, None)
    a.MoveTo(Pen(i), x, y, 0.0, false)
    return a
EndFunction

Function GoPens()
    Player.MoveTo(PenListBooth, 0.0, 0.0, 10.0, true)
    Utility.Wait(4.0)
EndFunction

; An object of base f placed in pen i, x / y / z from its centre.
ObjectReference Function PutPen(Form f, Int i, Float x, Float y, Float z)
    ObjectReference o = Pen(i).PlaceAtMe(f, 1, false, false)
    o.MoveTo(Pen(i), x, y, z, false)
    return o
EndFunction

; Deletes every reference of base f lying in the first n pens.
Function SweepPens(Form f, Int n)
    Int i = 0
    While i < n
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
